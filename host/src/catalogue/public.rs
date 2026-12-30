//! A public index of plugins (docs/catalogue.md, 「The public index」): the repositories carrying a topic, each read
//! and previewed as an install would, written as the file every installation searches. A run keeps what it read in a
//! state file, so the next one reads only the repositories pushed to since.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bmo_tool::manifest::Text;
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use super::index::{Found, Github};
use super::repository::{self, Unread, word};
use super::{FALLBACK_LANGUAGE, ListingIcon, MEMORY_PACK_KIND, PictureType, preview};
use crate::files;
use crate::records::sha256_hex;

/// The format of `index.json` and of the state file.
const FORMAT: u32 = 1;

/// The most bytes an index holds.
pub const INDEX_MOST: usize = 16 * 1024 * 1024;

// Raised where an entry is read differently, so a repository read under a lower number is read once more.
const READ_AS: u32 = 1;

// The most repositories one run reads; the rest wait for the next.
const READ_MOST: usize = 500;
// How long a refusal stands for a repository nothing was pushed to.
const REFUSAL_STANDS: TimeDelta = TimeDelta::days(7);
// A state file unchanged is written all the same after this long, so its repository stays active.
const STATE_AGES: TimeDelta = TimeDelta::days(30);
const ADULT_TOPIC: &str = "nsfw";

const NAME_MOST: usize = 100;
const TITLE_MOST: usize = 200;
const DESCRIPTION_MOST: usize = 1024;
const DEVELOPER_MOST: usize = 100;
const REASON_MOST: usize = 300;

/// `index.toml`, what the list's owner says of it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
  title: String,
  topic: String,
  #[serde(default)]
  blocked: Vec<Block>,
  /// Repositories marked for adults whatever they say of themselves.
  #[serde(default)]
  adult: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Block {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  repository: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  owner: Option<String>,
  reason: Reason,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Reason {
  Malicious,
  Rules,
}

impl Config {
  fn read(path: &Path) -> Result<Self, String> {
    let said = |why: String| format!("{}: {why}", path.display());
    let text = fs::read_to_string(path).map_err(|why| said(why.to_string()))?;
    let config: Self = toml::from_str(&text).map_err(|why| said(why.to_string()))?;

    if config.blocked.iter().any(|one| one.repository.is_some() == one.owner.is_some()) {
      return Err(said("each blocked entry names a repository or an owner, one of the two".to_owned()));
    }

    // A name that matches nothing would leave what it means to block listed.
    let repository = |one: &str| one.split_once('/').is_some_and(|(owner, name)| word(owner) && word(name));
    let repositories = config.blocked.iter().filter_map(|one| one.repository.as_ref()).chain(&config.adult);

    if let Some(one) = repositories.into_iter().find(|one| !repository(one)) {
      return Err(said(format!("{one:?} is no <owner>/<name>")));
    }

    if let Some(one) = config.blocked.iter().filter_map(|one| one.owner.as_ref()).find(|one| !word(one)) {
      return Err(said(format!("{one:?} is no owner's name")));
    }

    Ok(config)
  }

  fn blocks(&self, repository: &str) -> bool {
    let owner = repository.split('/').next().unwrap_or_default();

    self.blocked.iter().any(|one| {
      one.repository.as_deref().is_some_and(|named| named.eq_ignore_ascii_case(repository))
        || one.owner.as_deref().is_some_and(|named| named.eq_ignore_ascii_case(owner))
    })
  }

  fn adult(&self, found: &Found) -> bool {
    found.topics.iter().any(|one| one.eq_ignore_ascii_case(ADULT_TOPIC))
      || self.adult.iter().any(|one| one.eq_ignore_ascii_case(&found.repository))
  }
}

/// One plugin as the index lists it, its stars beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
  repository: String,
  commit: String,
  name: String,
  kind: String,
  titles: BTreeMap<String, String>,
  descriptions: BTreeMap<String, String>,
  language: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  category: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  developer: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  icon_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  icon: Option<Icon>,
  kinds: BTreeMap<String, usize>,
  updated_at: String,
  /// In the state file, the maker's own mark; in the index, whether anything marks it.
  adult: bool,
}

/// The icon file of the commit read, which a reader fetches from the repository and holds to its hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Icon {
  path: String,
  sha256: String,
  #[serde(rename = "type")]
  kind: PictureType,
}

/// What the state file keeps of one repository.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
  repository: String,
  /// When it was first found or last tried, the order repositories are read in.
  queued_at: String,
  /// When it was last read through, none where it never was.
  #[serde(default)]
  read_at: Option<String>,
  /// The push that reading saw.
  #[serde(default)]
  pushed_at: Option<String>,
  /// The `READ_AS` that reading was made under.
  #[serde(default)]
  read_as: u32,
  #[serde(default)]
  plugin: Option<Entry>,
  #[serde(default)]
  refused: Option<String>,
}

impl Kept {
  fn due(&self, found: &Found, now: DateTime<Utc>) -> bool {
    let Some(read_at) = &self.read_at else {
      return true;
    };
    let aged = DateTime::parse_from_rfc3339(read_at)
      .map_or(true, |at| now.signed_duration_since(at) >= REFUSAL_STANDS);

    self.read_as < READ_AS || self.pushed_at != found.pushed_at || (self.refused.is_some() && aged)
  }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
  format: u32,
  written_at: String,
  repositories: BTreeMap<String, Kept>,
}

impl State {
  // None on the first run; a file that does not read is an error, never an empty state.
  fn read(path: &Path) -> Result<Option<Self>, String> {
    let said = |why: String| format!("{}: {why}", path.display());
    let text = match fs::read_to_string(path) {
      Ok(text) => text,
      Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(why) => return Err(said(why.to_string())),
    };
    let state: Self = serde_json::from_str(&text).map_err(|why| said(why.to_string()))?;

    if state.format != FORMAT {
      return Err(said(format!("its format is {}, not {FORMAT}", state.format)));
    }

    Ok(Some(state))
  }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Index<'a> {
  format: u32,
  title: &'a str,
  site: String,
  report: String,
  topic: &'a str,
  built_at: String,
  plugins: Vec<Listed>,
  blocked: &'a [Block],
}

#[derive(Serialize)]
struct Listed {
  #[serde(flatten)]
  entry: Entry,
  stars: u64,
}

/// What one run of an index is given.
pub struct Run<'a> {
  /// `index.toml`.
  pub config: &'a Path,
  /// The state file, read where it stands and written where it changed.
  pub state: &'a Path,
  /// The folder `index.json` is written into.
  pub out: &'a Path,
  /// The list's own repository, `<owner>/<name>`, which its site and report addresses are made of.
  pub repository: &'a str,
  pub github: &'a Github,
  /// The address repositories are cloned from, `<git>/<owner>/<name>.git`.
  pub git: &'a str,
  pub now: DateTime<Utc>,
}

struct Scratch(PathBuf);

impl Scratch {
  fn new() -> Self {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let count = RUNS.fetch_add(1, Ordering::Relaxed);

    Self(std::env::temp_dir().join(format!("bmo-index-{}-{count}", std::process::id())))
  }
}

impl Drop for Scratch {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

/// One run: the repositories found, those pushed to since read again, the index and the state written. A search that
/// cannot be read whole writes nothing. What happened to a repository is added to `said`.
pub async fn build(run: &Run<'_>, said: &mut Vec<String>) -> Result<(), String> {
  let config = Config::read(run.config)?;
  let held = State::read(run.state)?;
  let known: Vec<String> = held
    .iter()
    .flat_map(|state| state.repositories.values())
    .map(|kept| kept.repository.clone())
    .filter(|repository| !config.blocks(repository))
    .collect();
  let found: BTreeMap<String, Found> = run
    .github
    .discover(&config.topic, &known)
    .await?
    .into_iter()
    .filter(|one| !config.blocks(&one.repository))
    .map(|one| (one.repository.to_ascii_lowercase(), one))
    .collect();
  let now = instant(run.now);
  let mut repositories: BTreeMap<String, Kept> = found
    .iter()
    .map(|(key, one)| {
      let kept = held.as_ref().and_then(|state| state.repositories.get(key)).cloned();
      let kept = kept.unwrap_or_else(|| Kept {
        repository: one.repository.clone(),
        queued_at: now.clone(),
        read_at: None,
        pushed_at: None,
        read_as: 0,
        plugin: None,
        refused: None,
      });

      (key.clone(), kept)
    })
    .collect();

  read_due(run, &found, &mut repositories, said).await;

  let index = index(run, &config, &found, &repositories)?;
  let stale = held.as_ref().is_none_or(|state| {
    state.repositories != repositories
      || DateTime::parse_from_rfc3339(&state.written_at)
        .map_or(true, |at| run.now.signed_duration_since(at) >= STATE_AGES)
  });
  let written = |path: &Path, text: &str| {
    files::write_whole(path, text.as_bytes()).map_err(|why| format!("{}: {why}", path.display()))
  };

  written(&run.out.join("index.json"), &index)?;

  if stale {
    let state = State {
      format: FORMAT,
      written_at: now,
      repositories,
    };
    let text = serde_json::to_string_pretty(&state).map_err(|why| why.to_string())?;

    written(run.state, &text)?;
  }

  Ok(())
}

// The repositories pushed to since they were read, the longest waiting first. One git could not read keeps what it
// had and is tried again.
async fn read_due(
  run: &Run<'_>,
  found: &BTreeMap<String, Found>,
  repositories: &mut BTreeMap<String, Kept>,
  said: &mut Vec<String>,
) {
  let mut due: Vec<(String, String)> = repositories
    .iter()
    .filter(|(key, kept)| kept.due(&found[*key], run.now))
    .map(|(key, kept)| (kept.queued_at.clone(), key.clone()))
    .collect();

  due.sort();

  // The order matters only where some wait, so only then does a failed try change the state.
  let crowded = due.len() > READ_MOST;

  if crowded {
    said.push(format!("{} repositories wait for the next run", due.len() - READ_MOST));
  }

  let scratch = Scratch::new();
  let now = instant(run.now);

  for (_, key) in due.into_iter().take(READ_MOST) {
    let one = &found[&key];
    let read = entry(run, &scratch.0, one).await;
    let Some(kept) = repositories.get_mut(&key) else {
      continue;
    };

    let (plugin, refused) = match read {
      Ok(plugin) => (Some(plugin), None),
      Err(Unread::Refused(why)) => {
        let why = one_line(&why);

        said.push(format!("{} is refused: {why}", one.repository));
        (None, Some(why))
      }
      Err(Unread::Failed(why)) => {
        said.push(format!("{} was not read: {}", one.repository, one_line(&why)));

        if crowded {
          kept.queued_at.clone_from(&now);
        }

        continue;
      }
    };

    kept.repository.clone_from(&one.repository);
    kept.queued_at.clone_from(&now);
    kept.read_at = Some(now.clone());
    kept.pushed_at.clone_from(&one.pushed_at);
    kept.read_as = READ_AS;
    kept.plugin = plugin;
    kept.refused = refused;
  }
}

// A reason may quote the repository's own text, so it is kept to one short line: a line starting `::` in a workflow's
// log is read as a command.
fn one_line(why: &str) -> String {
  let words: Vec<&str> = why
    .split(|c: char| c.is_whitespace() || c.is_control())
    .filter(|one| !one.is_empty())
    .collect();

  words.join(" ").chars().take(REASON_MOST).collect()
}

// What a preview says that an entry is made of.
#[derive(Deserialize)]
struct Preview {
  kind: String,
  name: String,
  title: Text,
  description: Text,
  language: Option<String>,
  parts: Vec<PreviewPart>,
  listing: Option<PreviewListing>,
  memories: Vec<IgnoredAny>,
  extension: Option<PreviewExtension>,
  #[serde(rename = "pictureFiles")]
  picture_files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct PreviewPart {
  kind: String,
}

#[derive(Deserialize)]
struct PreviewListing {
  category: Option<String>,
  developer: Option<String>,
  icon: Option<ListingIcon>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewExtension {
  #[serde(default)]
  adult: bool,
  icon_name: Option<String>,
}

// One repository read as the entry it is listed by.
async fn entry(run: &Run<'_>, scratch: &Path, found: &Found) -> Result<Entry, Unread> {
  let (owner, name) = found.repository.split_once('/').unwrap_or_default();
  let checkout = repository::read(run.git, owner, name, None, scratch).await?;
  let previewed = preview(scratch, &checkout.bundle, Some(name)).map_err(Unread::Refused)?;
  let read: Preview = serde_json::from_value(previewed)
    .map_err(|why| Unread::Failed(format!("its preview does not read: {why}")))?;
  let language = read.language.unwrap_or_else(|| FALLBACK_LANGUAGE.to_owned());
  let titles = read.title.by_locale(&language);
  let descriptions = read.description.by_locale(&language);
  let (category, developer, icon) =
    read.listing.map_or((None, None, None), |one| (one.category, one.developer, one.icon));
  let (adult, icon_name) = read.extension.map_or((false, None), |one| (one.adult, one.icon_name));
  let (icon_name, file) = match icon {
    Some(ListingIcon::Name(named)) => (Some(named), None),
    Some(ListingIcon::Svg(svg)) => (icon_name, Some((sha256_hex(svg.as_bytes()), PictureType::Svg))),
    Some(ListingIcon::Picture(picture)) => (icon_name, Some((picture.sha256, picture.kind))),
    None => (icon_name, None),
  };
  let icon = file.and_then(|(sha256, kind)| {
    let path = read.picture_files.get(&sha256)?.clone();

    Some(Icon { path, sha256, kind })
  });

  // An entry a reader refuses would cost it the whole file.
  let past = |most: usize, text: &str| text.chars().count() > most;

  // A repository of skills written for another tool may describe itself nowhere, and installs all the same.
  if titles.is_empty() {
    return Err(Unread::Refused("it has no title".to_owned()));
  }

  if past(NAME_MOST, &read.name)
    || titles.values().any(|one| past(TITLE_MOST, one))
    || descriptions.values().any(|one| past(DESCRIPTION_MOST, one))
    || developer.as_deref().is_some_and(|one| past(DEVELOPER_MOST, one))
  {
    return Err(Unread::Refused(format!(
      "a listed name holds at most {NAME_MOST} characters, a title {TITLE_MOST}, a description \
       {DESCRIPTION_MOST} and a developer {DEVELOPER_MOST}"
    )));
  }

  let mut kinds = BTreeMap::new();

  for part in read.parts {
    *kinds.entry(part.kind).or_insert(0) += 1;
  }

  if !read.memories.is_empty() {
    kinds.entry(MEMORY_PACK_KIND.to_owned()).or_insert(1);
  }

  let committed = i64::try_from(checkout.committed_at)
    .ok()
    .and_then(|at| DateTime::from_timestamp(at, 0))
    .unwrap_or(run.now);

  Ok(Entry {
    repository: found.repository.clone(),
    commit: checkout.commit,
    name: read.name,
    kind: read.kind,
    titles,
    descriptions,
    language,
    category,
    developer,
    icon_name,
    icon,
    kinds,
    updated_at: instant(committed.min(run.now)),
    adult,
  })
}

fn index(
  run: &Run<'_>,
  config: &Config,
  found: &BTreeMap<String, Found>,
  repositories: &BTreeMap<String, Kept>,
) -> Result<String, String> {
  let plugins = repositories
    .iter()
    .filter_map(|(key, kept)| {
      let mut entry = kept.plugin.clone()?;
      let one = &found[key];

      entry.repository.clone_from(&one.repository);
      entry.adult |= config.adult(one);
      Some(Listed {
        entry,
        stars: one.stars,
      })
    })
    .collect();
  let site = format!("https://github.com/{}", run.repository);
  let index = Index {
    format: FORMAT,
    title: &config.title,
    report: format!("{site}/issues/new?template=report.yml"),
    site,
    topic: &config.topic,
    built_at: instant(run.now),
    plugins,
    blocked: &config.blocked,
  };
  let text = serde_json::to_string(&index).map_err(|why| why.to_string())?;

  if text.len() > INDEX_MOST {
    return Err(format!("the index holds {} bytes, more than {INDEX_MOST}", text.len()));
  }

  Ok(text)
}

fn instant(at: DateTime<Utc>) -> String {
  at.to_rfc3339_opts(SecondsFormat::Secs, true)
}
