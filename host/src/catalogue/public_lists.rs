//! The public plugin lists the store reads (docs/catalogue.md, 「The public lists」): which the setting names, each
//! list's file as last read and the search over the files. Every text of a file is a stranger's.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bmo_pocket_client::catalogue::{
  CatalogueIndexes, CataloguePublicIcon, CataloguePublicPage, CataloguePublicPlugin, CataloguePublicSource,
};
use chrono::DateTime;
use flate2::read::GzDecoder;
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url, header};
use serde::Deserialize;
use tokio::task::JoinHandle;

use super::refused::Refused;
use super::repository::word;
use super::shop::Shop;
use super::store::{self, ReadList, is_hash};
use super::upstreams::Upstreams;
use super::view;
use crate::records::{now_ms, sha256_hex};

const LISTS_MOST: usize = 10;

// The host the listed icons stand on, and the folder a mirror holds them under.
const PICTURE_HOST: &str = "raw.githubusercontent.com";
const SVG: &str = "image/svg+xml";
// The types a picture is served as.
const TYPES: [&str; 3] = ["image/png", "image/jpeg", SVG];
// An icon's most bytes (the tool host's `docs/catalogue.md`, 「The listing」).
const SVG_ICON_MOST: usize = 64 * 1024;
const RASTER_ICON_MOST: usize = 512 * 1024;
const FAILED_FOR: Duration = Duration::from_secs(10 * 60);
const REMEMBERED_MOST: usize = 2000;
// How many entries naming one hash are tried for its bytes.
const SPOTS_MOST: usize = 3;

const WAIT: Duration = Duration::from_secs(30);
const BODY_MOST: usize = 16 * 1024 * 1024;
// How long a kept file stands before it is looked at again, and a list never read before it is asked again.
const HELD_FOR: i64 = 6 * 60 * 60 * 1000;
const UNREAD_FOR: i64 = 5 * 60 * 1000;

const PAGE: usize = 24;
const OTHER: &str = "other";
const KINDS: [&str; 7] = ["app", "skill", "mcp", "persona", "system-prompt", "voice", "memory-pack"];
const SEVERAL: &str = "plugin";

// What the file format bounds, in characters (the tool host's `docs/catalogue.md`, 「The public index」).
const NAME_MOST: usize = 100;
const TITLE_MOST: usize = 200;
const DESCRIPTION_MOST: usize = 1024;
const DEVELOPER_MOST: usize = 100;

/// Whether a setting holds: at most ten lists, each a GitHub repository or an `https` `.json` address named once,
/// and every block an owner or an `<owner>/<name>`.
pub fn holds_setting(asked: &CatalogueIndexes) -> bool {
  let mut named = BTreeSet::new();
  let lists = asked.lists.len() <= LISTS_MOST
    && asked
      .lists
      .iter()
      .all(|list| file_address(&list.address).is_some_and(|url| named.insert(one_name(&url))));
  let blocked = asked.blocked.iter().all(|one| match one.split_once('/') {
    Some((owner, name)) => word(owner) && word(name),
    None => word(one),
  });

  lists && blocked
}

/// The host's own setting written, or forgotten for the default, under the lock a handover writes it under.
pub fn write_setting(data_root: &Path, asked: Option<&CatalogueIndexes>) -> Result<(), String> {
  let _locked = crate::files::lock(&store::folder(data_root), "handover.lock")
    .map_err(|why| format!("the setting of the public lists could not be locked: {why}"))?;

  store::write_lists(data_root, asked)?;
  forget_spots();
  Ok(())
}

/// The address a list's file is read at: a GitHub repository's `index.json` on its Pages, else the `https` address
/// ending in `.json` itself; none for anything else.
pub fn file_address(address: &str) -> Option<Url> {
  let url = Url::parse(address).ok()?;

  if url.scheme() != "https"
    || !url.username().is_empty()
    || url.password().is_some()
    || url.port().is_some()
    || url.fragment().is_some()
  {
    return None;
  }

  if url.host_str()? != "github.com" {
    return url.path().ends_with(".json").then_some(url);
  }

  let path = url.path().strip_prefix('/')?;
  let (owner, name) = path.strip_suffix('/').unwrap_or(path).split_once('/')?;
  let name = name.strip_suffix(".git").unwrap_or(name);

  if url.query().is_some() || !word(owner) || !word(name) {
    return None;
  }

  Url::parse(&format!("https://{owner}.github.io/{name}/index.json")).ok()
}

// What tells two lists apart: GitHub takes a repository's name in either case.
fn one_name(url: &Url) -> String {
  let pages = url.host_str().is_some_and(|host| host.ends_with(".github.io"));

  if pages { url.as_str().to_ascii_lowercase() } else { url.as_str().to_owned() }
}

/// The lists due a look read again: those never asked before are waited for, the rest go on behind the caller, their
/// tasks answered.
pub async fn refresh(
  data_root: &Path,
  upstreams: &Upstreams,
  addresses: &[&str],
) -> Result<Vec<JoinHandle<()>>, String> {
  let (mut first, mut behind) = (Vec::new(), Vec::new());

  for address in addresses {
    let Some(new) = claim(data_root, address)? else {
      continue;
    };
    let base = upstreams.lists.clone();
    let task = tokio::spawn(look(data_root.to_owned(), base, (*address).to_owned()));

    if new { first.push(task) } else { behind.push(task) }
  }

  futures_util::future::join_all(first).await;
  Ok(behind)
}

// One change of a list's file at a time.
static KEEPING: Mutex<()> = Mutex::new(());

fn keep(data_root: &Path, address: &str, change: impl FnOnce(&mut ReadList)) -> Result<(), String> {
  let _held = locked(&KEEPING);
  let mut read = store::read_list(data_root, address);

  change(&mut read);
  store::keep_read_list(data_root, address, &read).map_err(|why| why.to_string())
}

// The look at a list taken for this caller where one is due, so readers at once ask it once; whether it is the first.
fn claim(data_root: &Path, address: &str) -> Result<Option<bool>, String> {
  let _held = locked(&KEEPING);
  let mut read = store::read_list(data_root, address);
  let now = now_ms() as i64;
  let new = read.asked_at == 0;
  let lasts = if read.body.is_empty() { UNREAD_FOR } else { HELD_FOR };

  if !new && read.asked_at > now - lasts {
    return Ok(None);
  }

  read.asked_at = now;
  store::keep_read_list(data_root, address, &read).map_err(|why| why.to_string())?;
  Ok(Some(new))
}

enum Answered {
  Unchanged,
  File { etag: String, body: String },
}

// One look at a list, what came of it kept. A look that fails leaves what was read standing.
async fn look(data_root: PathBuf, base: Option<String>, address: String) {
  if let Err(why) = looked(&data_root, base.as_deref(), &address).await {
    eprintln!("catalogue: the look at the list {address} was not kept: {why}");
  }
}

async fn looked(data_root: &Path, base: Option<&str>, address: &str) -> Result<(), String> {
  let kept = store::read_list(data_root, address);
  // A kept file that no longer reads is asked whole, or an unchanged answer would pin it.
  let etag = (!kept.etag.is_empty() && File::read(&kept.body).is_ok()).then_some(kept.etag.as_str());
  let answered = match read_at_address(base, address) {
    Some(url) => fetch(url, etag).await,
    None => Err("it is no list's address".to_owned()),
  };
  let now = now_ms() as i64;

  if matches!(answered, Ok(Answered::File { .. })) {
    forget_spots();
  }

  keep(data_root, address, |read| match answered {
    Ok(Answered::Unchanged) => {
      read.read_at = now;
      read.failure.clear();
    }
    Ok(Answered::File { etag, body }) => {
      (read.etag, read.body, read.read_at) = (etag, body, now);
      read.failure.clear();
    }
    Err(why) => read.failure = why,
  })
}

fn read_at_address(base: Option<&str>, address: &str) -> Option<Url> {
  let url = file_address(address)?;
  let Some(base) = base else {
    return Some(url);
  };
  let mut mirrored = Url::parse(base).ok()?;

  mirrored
    .path_segments_mut()
    .ok()?
    .pop_if_empty()
    .push(url.host_str()?)
    .extend(url.path_segments()?);
  mirrored.set_query(url.query());
  Some(mirrored)
}

// A redirect is not followed: no answer of a list or a repository sends the server to another address.
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
  Client::builder()
    .redirect(Policy::none())
    .build()
    .expect("a client of no redirects builds")
});

async fn fetch(url: Url, etag: Option<&str>) -> Result<Answered, String> {
  let unread = |why: reqwest::Error| format!("the list was not read: {why}");
  let large = || format!("the list holds more than {BODY_MOST} bytes");
  let mut asked = CLIENT.get(url).timeout(WAIT).header(header::ACCEPT_ENCODING, "gzip");

  if let Some(etag) = etag {
    asked = asked.header(header::IF_NONE_MATCH, etag);
  }

  let mut answer = asked.send().await.map_err(unread)?;

  match answer.status() {
    StatusCode::NOT_MODIFIED if etag.is_some() => return Ok(Answered::Unchanged),
    StatusCode::OK => {}
    status => return Err(format!("the list answered {status}")),
  }

  let said = |name| answer.headers().get(name).and_then(|one| one.to_str().ok()).map(str::to_owned);
  let etag = said(header::ETAG).unwrap_or_default();
  let encoding = said(header::CONTENT_ENCODING);
  let mut body = Vec::new();

  while let Some(chunk) = answer.chunk().await.map_err(unread)? {
    if body.len() + chunk.len() > BODY_MOST {
      return Err(large());
    }

    body.extend_from_slice(&chunk);
  }

  let body = match encoding.as_deref() {
    None | Some("identity") => body,
    Some("gzip") => {
      let mut unpacked = Vec::new();

      GzDecoder::new(body.as_slice())
        .take(BODY_MOST as u64 + 1)
        .read_to_end(&mut unpacked)
        .map_err(|why| format!("the list does not unpack: {why}"))?;

      if unpacked.len() > BODY_MOST {
        return Err(large());
      }

      unpacked
    }
    Some(other) => return Err(format!("the list is encoded as {other}")),
  };
  let body = String::from_utf8(body).map_err(|_| "the list is no text".to_owned())?;

  File::read(&body)?;
  Ok(Answered::File { etag, body })
}

/// A list's file, `index.json`.
#[derive(Deserialize)]
struct File {
  format: u32,
  title: String,
  site: String,
  report: String,
  topic: String,
  plugins: Vec<CataloguePublicPlugin>,
  blocked: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
  repository: Option<String>,
  owner: Option<String>,
  #[serde(rename = "reason")]
  _reason: Reason,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reason {
  Malicious,
  Rules,
}

fn repository_name(one: &str) -> bool {
  one.split_once('/').is_some_and(|(owner, name)| word(owner) && word(name))
}

// Whether a plugin's entry is one the format allows.
fn holds(one: &CataloguePublicPlugin) -> bool {
  let within = |most: usize, text: &str| text.chars().count() <= most;
  let kind = |kind: &str| KINDS.contains(&kind);

  repository_name(&one.repository)
    && one.commit.len() == 40
    && one.commit.bytes().all(|byte| byte.is_ascii_hexdigit())
    && within(NAME_MOST, &one.name)
    && (one.kind == SEVERAL || kind(&one.kind))
    && !one.titles.is_empty()
    && one.titles.values().all(|title| within(TITLE_MOST, title))
    && one.descriptions.values().all(|text| within(DESCRIPTION_MOST, text))
    && one.developer.as_deref().is_none_or(|developer| within(DEVELOPER_MOST, developer))
    && one.kinds.keys().all(|key| kind(key))
    && one.icon.as_ref().is_none_or(icon_holds)
    && DateTime::parse_from_rfc3339(&one.updated_at).is_ok()
}

// Whether an icon names a file inside its repository, by a hash and a picture's type.
fn icon_holds(icon: &CataloguePublicIcon) -> bool {
  !icon.path.contains('\\')
    && icon.path.split('/').all(|part| !matches!(part, "" | "." | ".."))
    && is_hash(&icon.sha256)
    && TYPES.contains(&icon.kind.as_str())
}

impl File {
  // The file read whole: one entry the format does not allow refuses all of it.
  fn read(body: &str) -> Result<Self, String> {
    let file: Self = serde_json::from_str(body).map_err(|why| format!("the list does not read: {why}"))?;
    let https = |address: &str| Url::parse(address).is_ok_and(|url| url.scheme() == "https");
    let block = |one: &Block| match (&one.repository, &one.owner) {
      (Some(repository), None) => repository_name(repository),
      (None, Some(owner)) => word(owner),
      _ => false,
    };

    if file.format != 1 {
      return Err(format!("the list's format is {}, not 1", file.format));
    }

    if !https(&file.site) || !https(&file.report) || !file.blocked.iter().all(block) {
      return Err("the list's addresses or blocks do not hold".to_owned());
    }

    if let Some(one) = file.plugins.iter().find(|one| !holds(one)) {
      let named: String = one.repository.chars().take(NAME_MOST).collect();

      return Err(format!("the list's entry {named:?} does not hold"));
    }

    Ok(file)
  }
}

#[derive(Clone, Copy)]
enum Sort {
  Popular,
  Newest,
  Name,
}

/// What a search of the public lists asks for.
pub struct Search {
  words: Vec<String>,
  category: Option<String>,
  contents: Option<&'static str>,
  sort: Sort,
  adult: bool,
  from: usize,
}

impl Search {
  /// The search the query's parameters ask, or the parameter that does not read and why.
  pub fn read(query: impl Fn(&str) -> Option<String>) -> Result<Self, (&'static str, &'static str)> {
    let given = |name| query(name).map(|one| one.trim().to_owned()).filter(|one| !one.is_empty());
    let contents = match given("contents") {
      None => None,
      Some(asked) => Some(
        KINDS
          .into_iter()
          .find(|kind| *kind == asked)
          .ok_or(("contents", "contents is one kind of item"))?,
      ),
    };
    let sort = match given("sort").as_deref() {
      None | Some("popular") => Sort::Popular,
      Some("newest") => Sort::Newest,
      Some("name") => Sort::Name,
      Some(_) => return Err(("sort", "sort is popular, newest or name")),
    };
    let adult = match given("adult").as_deref() {
      None | Some("false") => false,
      Some("true") => true,
      Some(_) => return Err(("adult", "adult is true or false")),
    };
    let from = match given("cursor") {
      None => 0,
      Some(cursor) => cursor.parse().map_err(|_| ("cursor", "cursor is the one a page answered"))?,
    };
    let words = given("q").unwrap_or_default().to_lowercase();

    Ok(Self {
      words: words.split_whitespace().map(str::to_owned).collect(),
      category: given("category"),
      contents,
      sort,
      adult,
      from,
    })
  }

  fn takes(&self, one: &CataloguePublicPlugin) -> bool {
    let texts = || {
      [&one.name, &one.repository]
        .into_iter()
        .chain(one.titles.values())
        .chain(one.descriptions.values())
        .chain(&one.developer)
        .map(|text| text.to_lowercase())
    };

    (self.adult || !one.adult)
      && self
        .category
        .as_deref()
        .is_none_or(|asked| one.category.as_deref().unwrap_or(OTHER) == asked)
      && self.contents.is_none_or(|kind| one.kinds.get(kind).is_some_and(|count| *count > 0))
      && self.words.iter().all(|word| texts().any(|text| text.contains(word.as_str())))
  }

  // Every order ends in the repository's name, so a page's bounds hold from one call to the next.
  fn order(&self, found: &mut [CataloguePublicPlugin]) {
    let named = |one: &CataloguePublicPlugin| one.repository.to_ascii_lowercase();

    match self.sort {
      Sort::Popular => found.sort_by_cached_key(|one| (Reverse(one.stars), named(one))),
      Sort::Newest => found.sort_by_cached_key(|one| {
        (Reverse(DateTime::parse_from_rfc3339(&one.updated_at).ok()), named(one))
      }),
      Sort::Name => found.sort_by_cached_key(|one| (one.name.to_lowercase(), named(one))),
    }
  }
}

// The repositories and owners left out, in lower case.
#[derive(Default)]
struct Left {
  repositories: BTreeSet<String>,
  owners: BTreeSet<String>,
}

impl Left {
  fn leave(&mut self, named: &str) {
    let set = if named.contains('/') { &mut self.repositories } else { &mut self.owners };

    set.insert(named.to_ascii_lowercase());
  }

  fn holds(&self, repository: &str) -> bool {
    let owner = repository.split('/').next().unwrap_or_default();

    self.repositories.contains(repository) || self.owners.contains(owner)
  }
}

// One list switched on, as last read.
struct Listing {
  address: String,
  kept: ReadList,
  file: Option<Result<File, String>>,
}

// The lists switched on, those due a look read again, and what they and the installation leave out.
async fn lists(data_root: &Path, upstreams: &Upstreams) -> Result<(Left, Vec<Listing>), String> {
  let setting = store::lists(data_root)?;
  let addresses: Vec<&str> =
    setting.lists.iter().filter(|list| list.on).map(|list| list.address.as_str()).collect();

  refresh(data_root, upstreams, &addresses).await?;

  let mut left = Left::default();
  let mut listings = Vec::new();

  for named in &setting.blocked {
    left.leave(named);
  }

  for address in addresses {
    let kept = store::read_list(data_root, address);
    let file = (!kept.body.is_empty()).then(|| File::read(&kept.body));

    if let Some(Ok(file)) = &file {
      for block in &file.blocked {
        for named in block.repository.iter().chain(&block.owner) {
          left.leave(named);
        }
      }
    }

    listings.push(Listing {
      address: address.to_owned(),
      kept,
      file,
    });
  }

  Ok((left, listings))
}

/// What the lists and the installation say of one repository.
pub struct Standing {
  /// The installation or a list read leaves it out.
  pub blocked: bool,
  /// A list switched on names it.
  pub listed: bool,
}

/// How `<owner>/<name>` stands with the lists switched on, those due a look read again first.
pub(super) async fn standing(shop: &Shop, repository: &str) -> Result<Standing, Refused> {
  let (left, listings) = lists(shop.data_root(), shop.upstreams()).await.map_err(Refused::bad)?;
  let listed = listings
    .iter()
    .filter_map(|list| list.file.as_ref()?.as_ref().ok())
    .any(|file| file.plugins.iter().any(|one| one.repository.eq_ignore_ascii_case(repository)));

  Ok(Standing {
    blocked: left.holds(&repository.to_ascii_lowercase()),
    listed,
  })
}

/// The page a search asks of the lists switched on, the lists due a look read again behind it.
pub async fn search(shop: &Shop, asked: &Search) -> Result<CataloguePublicPage, Refused> {
  let (left, listings) = lists(shop.data_root(), shop.upstreams()).await.map_err(Refused::failed)?;
  let mut found: BTreeMap<String, CataloguePublicPlugin> = BTreeMap::new();
  let mut adult = BTreeSet::new();
  let mut sources = Vec::new();

  for Listing {
    address,
    kept,
    file,
  } in listings
  {
    let mut source = CataloguePublicSource {
      address: address.clone(),
      title: None,
      site: None,
      report: None,
      topic: None,
      read_at: (kept.read_at > 0).then_some(kept.read_at),
      failure: (!kept.failure.is_empty()).then_some(kept.failure),
    };

    match file {
      Some(Ok(file)) => {
        source.title = Some(file.title);
        source.site = Some(file.site);
        source.report = Some(file.report);
        source.topic = Some(file.topic);

        for mut one in file.plugins {
          let key = one.repository.to_ascii_lowercase();

          if one.adult {
            adult.insert(key.clone());
          }

          found.entry(key).or_insert_with(|| {
            address.clone_into(&mut one.source);
            one
          });
        }
      }
      Some(Err(why)) => source.failure = Some(why),
      None => {}
    }

    sources.push(source);
  }

  let mut found: Vec<CataloguePublicPlugin> = found
    .into_iter()
    .filter(|(key, _)| !left.holds(key))
    .map(|(key, mut one)| {
      one.adult |= adult.contains(&key);
      one
    })
    .filter(|one| asked.takes(one))
    .collect();

  asked.order(&mut found);

  let total = found.len();
  let next = asked.from.saturating_add(PAGE);
  let items: Vec<CataloguePublicPlugin> = found.into_iter().skip(asked.from).take(PAGE).collect();

  remember(shop.data_root(), &items);

  Ok(CataloguePublicPage {
    items,
    total: total as u64,
    next_cursor: (next < total).then(|| next.to_string()),
    sources,
  })
}

// Where a listed icon's bytes stand in its repository.
#[derive(Clone)]
struct Spot {
  repository: String,
  commit: String,
  path: String,
  kind: String,
}

impl Spot {
  fn of(one: &CataloguePublicPlugin) -> Option<(String, Self)> {
    let icon = one.icon.as_ref()?;
    let spot = Self {
      repository: one.repository.clone(),
      commit: one.commit.clone(),
      path: icon.path.clone(),
      kind: icon.kind.clone(),
    };

    Some((icon.sha256.clone(), spot))
  }

  fn address(&self, base: Option<&str>) -> Option<Url> {
    let mut url = Url::parse(base.unwrap_or(&format!("https://{PICTURE_HOST}"))).ok()?;

    {
      let mut segments = url.path_segments_mut().ok()?;

      segments.pop_if_empty();

      if base.is_some() {
        segments.push(PICTURE_HOST);
      }

      segments
        .extend(self.repository.split('/'))
        .push(&self.commit)
        .extend(self.path.split('/'));
    }

    Some(url)
  }
}

// The icons of the pages searched, by the data root and the hash, so a page does not read the lists once for each.
type Spots = BTreeMap<(PathBuf, String), Vec<Spot>>;

static SPOTS: LazyLock<Mutex<Spots>> = LazyLock::new(Mutex::default);
static FAILED: LazyLock<Mutex<BTreeMap<String, Instant>>> = LazyLock::new(Mutex::default);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// What a setting or a list read anew leaves out is not to be fetched from memory.
pub(super) fn forget_spots() {
  locked(&SPOTS).clear();
}

fn remember(data_root: &Path, items: &[CataloguePublicPlugin]) {
  let mut page: BTreeMap<String, Vec<Spot>> = BTreeMap::new();

  for (sha256, spot) in items.iter().filter_map(Spot::of) {
    page.entry(sha256).or_default().push(spot);
  }

  let mut spots = locked(&SPOTS);

  if spots.len() > REMEMBERED_MOST {
    spots.clear();
  }

  for (sha256, named) in page {
    spots.insert((data_root.to_owned(), sha256), named);
  }
}

// The entries of the lists switched on that name the hash, blocked repositories left out.
async fn named(data_root: &Path, upstreams: &Upstreams, sha256: &str) -> Result<Vec<Spot>, String> {
  let held = locked(&SPOTS).get(&(data_root.to_owned(), sha256.to_owned())).cloned();

  if let Some(spots) = held {
    return Ok(spots);
  }

  let (left, listings) = lists(data_root, upstreams).await?;

  Ok(
    listings
      .into_iter()
      .filter_map(|list| list.file?.ok())
      .flat_map(|file| file.plugins)
      .filter(|one| !left.holds(&one.repository.to_ascii_lowercase()))
      .filter_map(|one| Spot::of(&one))
      .filter(|(hash, _)| hash == sha256)
      .map(|(_, spot)| spot)
      .take(SPOTS_MOST)
      .collect(),
  )
}

// The bytes of one spot, kept only where they are the ones listed.
async fn fetched(url: Url, most: usize, sha256: &str) -> Result<Vec<u8>, String> {
  let unread = |why: reqwest::Error| format!("the icon was not read: {why}");
  let mut answer = CLIENT.get(url).timeout(WAIT).send().await.map_err(unread)?;

  if answer.status() != StatusCode::OK {
    return Err(format!("the icon answered {}", answer.status()));
  }

  let mut body = Vec::new();

  while let Some(chunk) = answer.chunk().await.map_err(unread)? {
    if body.len() + chunk.len() > most {
      return Err(format!("the icon holds more than {most} bytes"));
    }

    body.extend_from_slice(&chunk);
  }

  if sha256_hex(&body) != sha256 {
    return Err("the icon is not the bytes its list names".to_owned());
  }

  Ok(body)
}

/// A kept picture's type and bytes, a listed icon not yet kept fetched from its repository first; a fetch that
/// failed is not tried again for ten minutes.
pub async fn picture(shop: &Shop, sha256: &str) -> Result<Option<(String, Vec<u8>)>, Refused> {
  let (root, hash) = (shop.data_root().to_owned(), sha256.to_owned());

  if let Some(kept) = view::blocking(move || Ok(store::picture(&root, &hash))).await? {
    return Ok(Some(kept));
  }

  let base = shop.upstreams().icons.as_deref();

  for spot in named(shop.data_root(), shop.upstreams(), sha256).await.map_err(Refused::failed)? {
    let Some(url) = spot.address(base) else {
      continue;
    };
    let address = url.to_string();

    if locked(&FAILED).get(&address).is_some_and(|at| at.elapsed() < FAILED_FOR) {
      continue;
    }

    let most = if spot.kind == SVG { SVG_ICON_MOST } else { RASTER_ICON_MOST };

    match fetched(url, most, sha256).await {
      Ok(bytes) => {
        if let Err(why) = store::keep_picture(shop.data_root(), &spot.kind, &bytes) {
          eprintln!("catalogue: the icon of {} was not kept: {why}", spot.repository);
        }

        return Ok(Some((spot.kind, bytes)));
      }
      Err(why) => {
        eprintln!("catalogue: {address}: {why}");

        let mut failed = locked(&FAILED);

        failed.retain(|_, at| at.elapsed() < FAILED_FOR);
        failed.insert(address, Instant::now());
      }
    }
  }

  Ok(None)
}
