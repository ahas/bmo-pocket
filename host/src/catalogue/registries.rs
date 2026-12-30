//! Outside skill registries (docs/catalogue.md, 「Installing from outside」): one adapter per registry, each
//! answering its own name, switch and reads, so every attached registry is asked the same way.

pub mod clawhub;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueRegistries, CatalogueRegistry, CatalogueRegistryHits, CatalogueRegistryPick,
  CatalogueRegistryPreview, CatalogueRegistryVerdict, RegistryRow,
};
use http::StatusCode;
use serde_json::{Value, json};

use super::judge::{Asked, Judge, Reader};
use super::refused::Refused;
use super::shop::Shop;
use super::store::Sourced;
use super::upstreams::Upstreams;
use super::{BUNDLE_MOST, Bundle, Catalogue, Permissions, Record, outside, publish, review, view};
use crate::records::{now_ms, sha256_hex};

// The bounds of what one version may bring.
const FILE_MOST: u64 = 512 * 1024;
const FILES_MOST: usize = 500;
const SKILL: &str = "skill";

/// A registry this build carries an adapter for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registry {
  ClawHub,
}

/// One file a version lists, as the registry states it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
  pub path: String,
  pub size: u64,
  pub sha256: String,
}

/// One version of a skill as its registry describes it.
#[derive(Clone, Debug)]
pub struct Described {
  pub publisher: String,
  pub slug: String,
  pub version: String,
  pub page: String,
  pub verdict: CatalogueRegistryVerdict,
  pub files: Vec<Listed>,
}

impl Registry {
  pub const ALL: [Self; 1] = [Self::ClawHub];

  pub fn id(self) -> &'static str {
    match self {
      Self::ClawHub => clawhub::ID,
    }
  }

  pub fn of(id: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|one| one.id() == id)
  }

  pub fn title(self) -> &'static str {
    match self {
      Self::ClawHub => clawhub::TITLE,
    }
  }

  pub fn site(self) -> &'static str {
    match self {
      Self::ClawHub => clawhub::SITE,
    }
  }

  pub fn attached_by_default(self) -> bool {
    match self {
      Self::ClawHub => clawhub::ATTACHED_BY_DEFAULT,
    }
  }

  /// The delegation chain's kind saying whether the registry is attached under a link.
  pub fn attached_key(self) -> String {
    format!("catalogue.registry.{}.attached", self.id())
  }

  fn base(self, upstreams: &Upstreams) -> &str {
    match self {
      Self::ClawHub => &upstreams.clawhub,
    }
  }

  /// The registry's skills for a query, or its most taken ones for an empty one.
  async fn hits(
    self,
    base: &str,
    query: &str,
    cursor: Option<&str>,
  ) -> Result<CatalogueRegistryHits, Refused> {
    match self {
      Self::ClawHub => clawhub::search(base, query, cursor).await,
    }
  }

  /// One version of a publisher's skill, the newest where none is named.
  async fn describe(
    self,
    base: &str,
    publisher: &str,
    slug: &str,
    version: Option<&str>,
  ) -> Result<Described, Refused> {
    match self {
      Self::ClawHub => clawhub::describe(base, publisher, slug, version).await,
    }
  }

  /// The exact bytes of one file of a version, unchecked against its listing.
  async fn file(self, base: &str, of: &Described, path: &str) -> Result<Vec<u8>, Refused> {
    match self {
      Self::ClawHub => clawhub::file(base, &of.publisher, &of.slug, &of.version, path).await,
    }
  }
}

/// Whether the registry is attached for the reader on the delegation chain.
async fn attached(judge: Judge<'_>, person: i64, registry: Registry) -> bool {
  Asked::default()
    .flag(judge, person, &registry.attached_key(), registry.attached_by_default())
    .await
}

async fn held_to(shop: &Shop, reader: &Reader, registry: Registry) -> Result<(), Refused> {
  if attached(shop.judge()?, reader.person(), registry).await {
    return Ok(());
  }

  Err(Refused::forbidden(format!("{} is not attached to the store here", registry.title())))
}

/// The registries attached for the reader.
pub async fn list(shop: &Shop, reader: &Reader) -> Result<CatalogueRegistries, Refused> {
  let judge = shop.judge()?;
  let mut items = vec![];

  for registry in Registry::ALL {
    if attached(judge, reader.person(), registry).await {
      items.push(CatalogueRegistry {
        id: registry.id().to_owned(),
        title: registry.title().to_owned(),
        site: registry.site().to_owned(),
      });
    }
  }

  Ok(CatalogueRegistries { items })
}

/// The registry's skills for a query, where it is attached for the reader.
pub async fn search(
  shop: &Shop,
  reader: &Reader,
  registry: Registry,
  query: &str,
  cursor: Option<&str>,
) -> Result<CatalogueRegistryHits, Refused> {
  held_to(shop, reader, registry).await?;
  registry.hits(registry.base(shop.upstreams()), query, cursor).await
}

// One version read whole: what the registry says of it, its files checked against that, what the item is and the
// source hash it would be pinned to.
struct Read {
  described: Described,
  files: BTreeMap<String, String>,
  item: Value,
  hash: String,
}

impl Read {
  fn word(&self, field: &str) -> &str {
    self.item[field].as_str().unwrap_or_default()
  }
}

// Whether the catalogue can keep a version of this name: it takes letters, digits, `-`, `_` and `.`, so a semver's
// build part has no name there.
fn nameable(version: &str) -> bool {
  !version.contains('+')
}

// Every listed path and size, judged before any file is fetched.
fn bounded(files: &[Listed]) -> Result<(), Refused> {
  if files.len() > FILES_MOST {
    return Err(Refused::bad(format!("the version holds more than {FILES_MOST} files")));
  }

  let mut bytes: u64 = 0;

  for one in files {
    let outside = one.path.contains('\\')
      || one.path.split('/').any(|part| part.is_empty() || part == "." || part == "..");

    if outside {
      return Err(Refused::bad(format!("{:?} is no path of a bundle", one.path)));
    }

    if one.size > FILE_MOST {
      return Err(Refused::bad(format!("{} is past the {FILE_MOST} bytes a file may hold", one.path)));
    }

    bytes = bytes.saturating_add(one.size);
  }

  if bytes > BUNDLE_MOST as u64 {
    return Err(Refused::bad(format!("the version holds more than {BUNDLE_MOST} bytes")));
  }

  Ok(())
}

// The version's files, each fetched and held to its listing: a version is taken whole or not at all, since a part
// of it would not be what the registry hashed and scanned.
async fn fetched(
  base: &str,
  registry: Registry,
  described: &Described,
) -> Result<BTreeMap<String, String>, Refused> {
  bounded(&described.files)?;

  let mut files = BTreeMap::new();
  let mut bytes = 0;

  for one in &described.files {
    let body = registry.file(base, described, &one.path).await?;

    if !sha256_hex(&body).eq_ignore_ascii_case(&one.sha256) {
      return Err(Refused::bad(format!("{} does not match the hash {} lists", one.path, registry.title())));
    }

    bytes += body.len();

    if bytes > BUNDLE_MOST {
      return Err(Refused::bad(format!("the version holds more than {BUNDLE_MOST} bytes")));
    }

    let text = String::from_utf8(body)
      .map_err(|_| Refused::bad(format!("{} is no text file, and an item's files are text", one.path)))?;

    files.insert(one.path.clone(), text);
  }

  Ok(files)
}

fn bundle_of(files: &BTreeMap<String, String>) -> Bundle {
  Bundle {
    files: files.clone(),
    pictures: None,
  }
}

async fn read_of(
  shop: &Shop,
  registry: Registry,
  publisher: &str,
  slug: &str,
  version: Option<&str>,
) -> Result<Read, Refused> {
  let base = registry.base(shop.upstreams());
  let described = registry.describe(base, publisher, slug, version).await?;

  if !nameable(&described.version) {
    return Err(Refused::bad(format!(
      "the catalogue keeps no version named {:?}: a `+` stands in it",
      described.version
    )));
  }

  let files = fetched(base, registry, &described).await?;
  let item = outside::previewed(shop, &bundle_of(&files), None).await?;

  if item["kind"] != SKILL {
    return Err(Refused::bad(format!(
      "{slug} is no skill, and the store takes skills alone from a registry"
    )));
  }

  let hash = super::source_hash(&files);

  Ok(Read {
    described,
    files,
    item,
    hash,
  })
}

/// What the store shows before it installs anything: the item as its own manifest gives it, the version and source
/// hash it would be pinned to and the registry's verdict.
pub async fn preview(
  shop: &Shop,
  reader: &Reader,
  registry: Registry,
  pick: &CatalogueRegistryPick,
) -> Result<CatalogueRegistryPreview, Refused> {
  held_to(shop, reader, registry).await?;

  let read = read_of(shop, registry, &pick.publisher, &pick.slug, pick.version.as_deref()).await?;
  let one = json!({
    "registry": registry.id(),
    "publisher": read.described.publisher,
    "slug": read.described.slug,
    "version": read.described.version,
    "sourceHash": read.hash,
    "page": read.described.page,
    "verdict": read.described.verdict,
    "fileCount": read.files.len(),
    "readme": read.files.get("README.md"),
    "kind": read.item["kind"],
    "name": read.item["name"],
    "title": read.item["title"],
    "description": read.item["description"],
    "language": read.item["language"],
    "permissions": read.item["permissions"],
    "memories": read.item["memories"],
    "extension": read.item["extension"],
  });

  serde_json::from_value(one).map_err(|why| Refused::bad(format!("the preview does not hold: {why}")))
}

// The two gates past the hashes: the registry's malware flag, then the review, which refuses where none comes back.
// Answers the report.
async fn judged(shop: &Shop, reader: &Reader, read: &Read) -> Result<String, Refused> {
  let (slug, version) = (&read.described.slug, &read.described.version);

  if read.described.verdict.state == "malicious" {
    return Err(Refused::forbidden(format!(
      "{slug} {version} is flagged as malware: {}",
      read.described.page
    )));
  }

  let asks: Permissions = serde_json::from_value(read.item["permissions"].clone())
    .map_err(|why| Refused::bad(format!("the preview does not read: {why}")))?;
  let lessons = read.item["memories"].as_array().map_or(0, Vec::len);
  let input = review::review_input(read.word("kind"), &asks, lessons, &json!(read.files));
  let reports = review::run(shop, &reader.account(), None, vec![(slug.clone(), input)]).await?;
  let report = review::joined(reports).map_err(|why| {
    Refused::bad(format!("{slug} {version} was not reviewed, so it is not installed: {why}"))
  })?;

  if !review::installs(&report) {
    return Err(Refused::new(
      StatusCode::FORBIDDEN,
      "forbidden",
      format!("the review refused {slug} {version}:\n{report}"),
    ));
  }

  Ok(report)
}

fn row_of(record: &Record) -> Option<&RegistryRow> {
  record.registry_origin.as_ref()?.value.as_ref()
}

fn came_from(record: &Record, registry: Registry, described: &Described) -> bool {
  row_of(record).is_some_and(|row| {
    row.registry == registry.id()
      && row.publisher.eq_ignore_ascii_case(&described.publisher)
      && row.slug == described.slug
  })
}

// The record a skill of this name would take as the reader's own item, where one stands: a skill takes its id, so
// one that stands for anything else is left alone.
async fn claimed(
  shop: &Shop,
  reader: &Reader,
  registry: Registry,
  read: &Read,
) -> Result<Option<Record>, Refused> {
  let id = outside::own_id(reader, &read.item);
  let kept = view::record_of(shop.data_root(), reader, &id).await?;

  if kept.as_ref().is_some_and(|kept| !came_from(kept, registry, &read.described)) {
    return Err(Refused::bad(format!(
      "you already have an item named {}, which this skill would overwrite",
      read.word("name")
    )));
  }

  Ok(kept)
}

async fn stand(
  catalogue: &Catalogue,
  id: &str,
  registry: Registry,
  read: &Read,
  account: &str,
) -> Result<(), Refused> {
  let row = RegistryRow {
    registry: registry.id().to_owned(),
    publisher: read.described.publisher.clone(),
    slug: read.described.slug.clone(),
    version: read.described.version.clone(),
    source_hash: read.hash.clone(),
    verdict: read.described.verdict.state.clone(),
    account: account.to_owned(),
    checked_at: now_ms() as i64,
    upstream: read.described.version.clone(),
    waiting: false,
  };
  let (catalogue, id) = (catalogue.clone(), id.to_owned());

  view::blocking(move || {
    super::set_registry_origin(&catalogue, &id, Some(row)).map(|_| ()).map_err(Refused::app)
  })
  .await
}

// The judged version kept as the reader's own item aimed at them alone, pinned, offered to their company and
// carrying the report it passed on. A version the catalogue already holds as its newest, byte for byte, is taken as
// it stands, since one name is shared once.
async fn keep(
  shop: &Shop,
  reader: &Reader,
  registry: Registry,
  read: &Read,
  report: String,
  language: &str,
) -> Result<String, Refused> {
  let place = outside::installer(reader)?.clone();
  let version = read.described.version.clone();
  let held = claimed(shop, reader, registry, read)
    .await?
    .filter(|kept| outside::standing_as(kept, &version, &read.hash).is_some());
  let record = match held {
    Some(record) => record,
    None => outside::share_own(shop, reader, bundle_of(&read.files), &version, language, None).await?,
  };
  let catalogue = shop.catalogue(reader)?;

  stand(&catalogue, &record.id, registry, read, &reader.account()).await?;
  publish::offer_to_company(shop.judge()?, &record.key, &place).await?;
  review::write(&catalogue, &record.id, &version, "written", report).await;
  Ok(record.id)
}

/// A registry's skill installed for the reader: the version and source hash they were shown read again, its files
/// checked against the registry's hashes, its malware flag and the review passed, then shared and installed.
pub async fn install(
  shop: &Shop,
  reader: &Reader,
  registry: Registry,
  pick: &CatalogueRegistryPick,
) -> Result<CatalogueApp, Refused> {
  held_to(shop, reader, registry).await?;
  outside::installer(reader)?;

  let (Some(version), Some(source_hash)) = (pick.version.as_deref(), pick.source_hash.as_deref()) else {
    return Err(Refused::bad("an install names the version and source hash it was shown"));
  };
  let language = outside::language(pick.language.as_deref())?;
  let read = read_of(shop, registry, &pick.publisher, &pick.slug, Some(version)).await?;

  if read.hash != source_hash {
    return Err(Refused::bad(format!(
      "{} is no longer what was shown: preview it again",
      read.described.slug
    )));
  }

  claimed(shop, reader, registry, &read).await?;

  let report = judged(shop, reader, &read).await?;
  let id = keep(shop, reader, registry, &read, report, language).await?;

  outside::install(shop, reader, &id).await
}

/// The newest version of the skill a copy came from, shared as a new version of the same item once it passes the
/// gates an install does; an item of no registry, or of one detached for the reader, has none.
pub(super) async fn share_newest(shop: &Shop, reader: &Reader, record: &Record) -> Result<(), Refused> {
  let Some(held) = row_of(record).cloned() else {
    return Ok(());
  };
  let Some(registry) = Registry::of(&held.registry) else {
    return Ok(());
  };

  if !attached(shop.judge()?, reader.person(), registry).await {
    return Ok(());
  }

  let base = registry.base(shop.upstreams());
  let newest = registry.describe(base, &held.publisher, &held.slug, None).await?.version;
  let catalogue = shop.catalogue(reader)?;

  looked_at(&catalogue, &record.id, &held, Some(newest.clone())).await?;

  if newest == held.version || !nameable(&newest) {
    return Ok(());
  }

  if held.account != reader.account() {
    return Err(Refused::forbidden("only the account an item was installed for asks for its update"));
  }

  let read = read_of(shop, registry, &held.publisher, &held.slug, Some(&newest)).await?;

  // A version that renames its skill would stand as another item beside this one.
  if outside::own_id(reader, &read.item) != record.id {
    return Err(Refused::bad(format!("{newest} names its skill {}: install it anew", read.word("name"))));
  }

  let report = judged(shop, reader, &read).await?;

  keep(shop, reader, registry, &read, report, super::FALLBACK_LANGUAGE).await?;
  Ok(())
}

// What a look upstream saw, noted on the row it was made of: nothing where the row is gone or stands elsewhere since,
// and a look that answered nothing takes its moment alone.
async fn looked_at(
  catalogue: &Catalogue,
  id: &str,
  seen: &RegistryRow,
  upstream: Option<String>,
) -> Result<(), Refused> {
  let (catalogue, id, seen) = (catalogue.clone(), id.to_owned(), seen.clone());

  view::blocking(move || {
    catalogue
      .note(&id, |record| {
        let Some(mut row) = row_of(record).cloned() else {
          return false;
        };

        if (&row.registry, &row.slug, &row.version) != (&seen.registry, &seen.slug, &seen.version) {
          return false;
        }

        row.checked_at = now_ms() as i64;

        if let Some(upstream) = upstream {
          row.waiting = upstream != row.version && nameable(&upstream);
          row.upstream = upstream;
        }

        // The host's own now, or the row handed over again would undo what was seen.
        record.registry_origin = Some(Sourced::own(Some(row)));
        true
      })
      .map_err(Refused::failed)
  })
  .await
}

// The rows now being looked at, so readers at once ask a registry once.
static LOOKING: LazyLock<Mutex<BTreeSet<PathBuf>>> = LazyLock::new(Mutex::default);

/// The looks upstream that have fallen behind made in the background.
pub fn look_behind(upstreams: &Upstreams, catalogue: &Catalogue, records: &[Record]) {
  let now = now_ms() as i64;

  for record in records {
    let Some(row) = row_of(record).filter(|row| now - row.checked_at > super::github::LOOK_AFTER).cloned()
    else {
      continue;
    };
    let Some(registry) = Registry::of(&row.registry) else {
      continue;
    };
    let claim = Path::new(&catalogue.root).join(&record.id);

    if !LOOKING.lock().unwrap_or_else(PoisonError::into_inner).insert(claim.clone()) {
      continue;
    }

    let (catalogue, id) = (catalogue.clone(), record.id.clone());
    let base = registry.base(upstreams).to_owned();

    tokio::spawn(async move {
      let upstream = registry
        .describe(&base, &row.publisher, &row.slug, None)
        .await
        .map(|newest| newest.version)
        .inspect_err(|why| {
          eprintln!("catalogue: the registry's newest of {id} was not read: {}", why.message);
        })
        .ok();

      if let Err(why) = looked_at(&catalogue, &id, &row, upstream).await {
        eprintln!("catalogue: the look of {id} was not kept: {}", why.message);
      }

      LOOKING.lock().unwrap_or_else(PoisonError::into_inner).remove(&claim);
    });
  }
}
