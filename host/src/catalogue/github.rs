//! An item of a GitHub repository (docs/catalogue.md, 「Installing from outside」): read at a ref, shown whole before
//! anything is kept, installed as the installer's own item pinned to its commit, and moved on when they ask.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueGithub, CataloguePreview, CatalogueReviewRoad, RepositoryRow,
};
use http::StatusCode;
use serde_json::{Value, json};

use super::judge::Reader;
use super::refused::Refused;
use super::repository::{self, Checkout, Unread, is_commit, word};
use super::shop::Shop;
use super::store::{self, Sourced};
use super::upstreams::Upstreams;
use super::{Bundle, Catalogue, Permissions, Record, outside, public_lists, publish, review, view};

/// The only host a repository is read from.
const GITHUB: &str = "github.com";
const WORD_MOST: usize = 100;
// What a row names the ref of an install that followed the repository's own default branch.
const DEFAULT_REF: &str = "HEAD";
// How long a row's look upstream stands before the host looks again.
pub(super) const LOOK_AFTER: i64 = 6 * 60 * 60 * 1000;
const SVG: &str = "image/svg+xml";

/// A repository asked for: `owner/name` and the ref it names, where the address gives one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
  owner: String,
  name: String,
  git_ref: Option<String>,
}

impl Source {
  fn named(&self) -> String {
    format!("{}/{}", self.owner, self.name)
  }

  fn address(&self) -> String {
    format!("https://{GITHUB}/{}/{}", self.owner, self.name)
  }
}

// A ref: a tag, a branch or a commit, kept to what reads as one path of a ref, so no address can carry an option or
// a credential.
fn git_ref_ok(one: &str) -> bool {
  !one.is_empty()
    && one.len() <= WORD_MOST
    && !one.starts_with(['-', '.', '/'])
    && !one.ends_with(['/', '.'])
    && !one.contains("..")
    && !one.contains("//")
    && one.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

// The address read: `https://github.com/<owner>/<name>`, its `/tree/<ref>` part, the short `<owner>/<name>` and its
// `<owner>/<name>@<ref>` form, each with or without `.git`. Anything of another host, or carrying a user, a port, a
// query or a fragment, is refused.
fn parse(text: &str) -> Result<Source, Refused> {
  let said = text.trim();
  let (rest, named) = match said.split_once('@') {
    Some((rest, git_ref)) if !rest.contains("//") => (rest, Some(git_ref)),
    _ => (said, None),
  };
  let rest = rest
    .trim()
    .trim_start_matches("https://")
    .trim_start_matches("http://")
    .trim_start_matches("github.com/");

  if rest.contains('@') || rest.contains("://") || rest.contains('?') {
    return Err(Refused::bad(format!("{said:?} is no GitHub repository address")));
  }

  // A copied address may end in a slash or in `.git`; each comes off once, so a repository named for its own
  // `.git` is never cut short.
  let rest = rest.strip_suffix('/').unwrap_or(rest);
  let rest = rest.strip_suffix(".git").unwrap_or(rest);
  let (owner, name, tree) = match rest.split('/').collect::<Vec<_>>().as_slice() {
    [owner, name] => (*owner, *name, None),
    [owner, name, "tree", git_ref] => (*owner, *name, Some(*git_ref)),
    _ => return Err(Refused::bad(format!("{said:?} names no <owner>/<name> repository of {GITHUB}"))),
  };
  let git_ref = match (tree.filter(|one| !one.is_empty()), named) {
    (tree, None) => tree,
    (_, git_ref) => git_ref,
  };
  let long = |one: &str| one.len() > WORD_MOST;

  if !word(owner) || !word(name) || long(owner) || long(name) {
    return Err(Refused::bad(format!("{said:?} names no repository of {GITHUB}")));
  }

  if let Some(git_ref) = git_ref.filter(|one| !git_ref_ok(one)) {
    return Err(Refused::bad(format!("{git_ref:?} is no ref of {GITHUB}")));
  }

  Ok(Source {
    owner: owner.to_owned(),
    name: name.to_owned(),
    git_ref: git_ref.map(str::to_owned),
  })
}

fn scratch(data_root: &Path) -> PathBuf {
  store::folder(data_root).join("staging")
}

fn unread(why: Unread) -> Refused {
  match why {
    Unread::Refused(why) if why.starts_with("picture-") => Refused::picture(why),
    why => Refused::bad(why.to_string()),
  }
}

async fn checkout(shop: &Shop, source: &Source) -> Result<Checkout, Refused> {
  let base = &shop.upstreams().github;
  let git_ref = source.git_ref.as_deref();

  repository::read(base, &source.owner, &source.name, git_ref, &scratch(shop.data_root()))
    .await
    .map_err(unread)
}

// A repository the lists or the installation leave out is read no further.
async fn admitted(shop: &Shop, source: &Source) -> Result<public_lists::Standing, Refused> {
  let standing = public_lists::standing(shop, &source.named()).await?;

  if standing.blocked {
    return Err(Refused::new(
      StatusCode::FORBIDDEN,
      "repository-blocked",
      format!("{} is blocked here, so nothing of it is installed", source.named()),
    ));
  }

  Ok(standing)
}

// The review a listed repository passes before anything of it is kept: each item on its own, every one ending on
// install. Answers the report.
async fn judged(
  shop: &Shop,
  reader: &Reader,
  source: &Source,
  bundle: &Bundle,
  previewed: &Value,
  road: Option<&CatalogueReviewRoad>,
) -> Result<String, Refused> {
  let named = source.named();
  let unreviewed = |why: String| {
    Refused::new(
      StatusCode::BAD_GATEWAY,
      "review-unavailable",
      format!("{named} was not reviewed, so it is not installed: {why}"),
    )
  };
  let unread = |why: serde_json::Error| Refused::bad(format!("the preview does not read: {why}"));
  let parts: Vec<super::Part> = serde_json::from_value(previewed["parts"].clone()).map_err(unread)?;
  let asks: Permissions = serde_json::from_value(previewed["permissions"].clone()).map_err(unread)?;
  let lessons = previewed["memories"].as_array().map_or(0, Vec::len);

  // With no item named, the review would be handed none of the files.
  if parts.is_empty() {
    return Err(unreviewed("its preview names no item".to_owned()));
  }

  let inputs = review::review_inputs(&parts, &asks, lessons, &bundle.files);
  let reports = review::run(shop, &reader.account(), road, inputs).await?;
  let every = reports.iter().all(|(_, report)| report.as_ref().is_ok_and(|one| review::installs(one)));
  let report = review::joined(reports).map_err(unreviewed)?;

  if !every {
    return Err(Refused::new(
      StatusCode::FORBIDDEN,
      "review-refused",
      format!("the review refused {named}:\n{report}"),
    ));
  }

  Ok(report)
}

// The pictures a preview's listing names by hash, kept so that a screen can show them.
fn keep_previewed(data_root: &Path, bundle: &Bundle, previewed: &Value) -> Result<(), Refused> {
  let listing = &previewed["listing"];
  let typed: BTreeMap<&str, &str> = listing["pictures"]
    .as_array()
    .into_iter()
    .flatten()
    .chain([&listing["icon"]["picture"]])
    .filter_map(|picture| Some((picture["sha256"].as_str()?, picture["type"].as_str()?)))
    .collect();

  for (sha256, path) in previewed["pictureFiles"].as_object().into_iter().flatten() {
    let Some(path) = path.as_str() else { continue };
    let binary = bundle.pictures.as_ref().and_then(|pictures| pictures.get(path));
    let bytes = match binary {
      Some(base64) => STANDARD.decode(base64).map_err(|why| Refused::bad(format!("{path}: {why}")))?,
      None => match bundle.files.get(path) {
        Some(text) => text.clone().into_bytes(),
        None => continue,
      },
    };
    // An SVG icon stands inline in the listing, so no picture of it names its type.
    let kind = typed.get(sha256.as_str()).copied().unwrap_or(SVG);

    store::keep_picture(data_root, kind, &bytes)
      .map_err(|why| Refused::failed(format!("{path} could not be kept: {why}")))?;
  }

  Ok(())
}

/// What is shown before anything is installed: the item as its own manifest gives it, what it contributes and asks
/// for, the commit it would be pinned to, and its README where the repository carries one.
pub async fn preview(shop: &Shop, url: &str) -> Result<CataloguePreview, Refused> {
  let source = parse(url)?;

  admitted(shop, &source).await?;

  let Checkout { bundle, commit, .. } = checkout(shop, &source).await?;
  let previewed = outside::previewed(shop, &bundle, Some(&source.name)).await?;
  let shown = json!({
    "repository": source.address(),
    "gitRef": source.git_ref,
    "commit": commit,
    "fileCount": bundle.files.len(),
    "readme": bundle.files.get("README.md"),
    "kind": previewed["kind"],
    "name": previewed["name"],
    "title": previewed["title"],
    "description": previewed["description"],
    "language": previewed["language"],
    "permissions": previewed["permissions"],
    "memories": previewed["memories"],
    "extension": previewed["extension"],
    "parts": previewed["parts"],
    "leftOut": previewed["leftOut"],
    // A plugin that gives no listing answers an empty one.
    "listing": previewed.get("listing").filter(|one| !one.is_null()).cloned().unwrap_or_else(|| json!({})),
  });
  let root = shop.data_root().to_owned();

  view::blocking(move || keep_previewed(&root, &bundle, &previewed)).await?;
  serde_json::from_value(shown).map_err(|why| Refused::bad(format!("the preview does not hold: {why}")))
}

// The install pinned: where it came from, what it is pinned to and the account that asked for it. What was once
// found in a public list stays so.
async fn pin(
  catalogue: &Catalogue,
  id: &str,
  source: &Source,
  commit: &str,
  account: &str,
  listed: bool,
) -> Result<(), Refused> {
  let row = RepositoryRow {
    repository: source.address(),
    git_ref: source.git_ref.clone().unwrap_or_else(|| DEFAULT_REF.to_owned()),
    commit: commit.to_owned(),
    account: account.to_owned(),
    checked_at: crate::records::now_ms() as i64,
    upstream: commit.to_owned(),
    waiting: false,
    listed,
  };
  let (catalogue, id) = (catalogue.clone(), id.to_owned());

  view::blocking(move || {
    catalogue
      .change(&id, |record| {
        let held = record.origin.as_ref().and_then(|origin| origin.value.as_ref());
        let listed = row.listed || held.is_some_and(|held| held.listed);

        record.origin = Some(Sourced::own(Some(RepositoryRow { listed, ..row })));
        Ok(())
      })
      .map(|_| ())
      .map_err(Refused::app)
  })
  .await
}

fn row_of(record: &Record) -> Option<&RepositoryRow> {
  record.origin.as_ref()?.value.as_ref()
}

// Whether the item was installed from this repository.
fn came_from(record: &Record, source: &Source) -> bool {
  row_of(record).is_some_and(|row| row.repository.eq_ignore_ascii_case(&source.address()))
}

/// The item of a repository installed for the reader: read, shared into their company's catalogue aimed at them
/// alone and offered to that company, then installed, with what it came from pinned to its commit. `commit` is the
/// one the reader was shown, refused where the ref stands elsewhere now. A repository a public list names is
/// installed only past the review; any other is reviewed once installed, on `road` where the receiver is named one.
pub async fn install(
  shop: &Shop,
  reader: &Reader,
  asked: &CatalogueGithub,
) -> Result<CatalogueApp, Refused> {
  let source = parse(&asked.url)?;
  let language = outside::language(asked.language.as_deref())?;
  let place = outside::installer(reader)?.clone();
  let standing = admitted(shop, &source).await?;
  let Checkout { bundle, commit, .. } = checkout(shop, &source).await?;
  let previewed = outside::previewed(shop, &bundle, Some(&source.name)).await?;

  if asked.commit.as_deref().is_some_and(|shown| !shown.trim().eq_ignore_ascii_case(&commit)) {
    return Err(Refused::new(
      StatusCode::CONFLICT,
      "repository-moved",
      format!("{} has moved since it was shown: preview it again", source.named()),
    ));
  }

  let version: String = commit.chars().take(12).collect();
  let catalogue = shop.catalogue(reader)?;
  let road = asked.review_road.as_ref();
  let mut report = None;
  let mut held = None;

  if standing.listed {
    let id = outside::own_id(reader, &previewed);
    let kept = view::record_of(shop.data_root(), reader, &id).await?;

    // A stranger's plugin of the same name would otherwise stand as a new version of the reader's own item.
    if kept.as_ref().is_some_and(|kept| !came_from(kept, &source)) {
      return Err(Refused::new(
        StatusCode::CONFLICT,
        "name-taken",
        format!("you already have an item of this name, which {} would overwrite", source.named()),
      ));
    }

    report = Some(judged(shop, reader, &source, &bundle, &previewed, road).await?);

    let hash = super::source_hash(&bundle.files);

    held = kept.filter(|kept| outside::standing_as(kept, &version, &hash).is_some());
  }

  let record = match held {
    Some(record) => record,
    None => outside::share_own(shop, reader, bundle, &version, language, Some(&source.name)).await?,
  };

  pin(&catalogue, &record.id, &source, &commit, &reader.account(), standing.listed).await?;
  publish::offer_to_company(shop.judge()?, &record.key, &place).await?;

  if let Some(report) = &report {
    review::write(&catalogue, &record.id, &version, "written", report.clone()).await;
  }

  let installed = outside::install(shop, reader, &record.id).await?;

  if report.is_none() {
    let road = asked.review_road.clone();

    review::spawn_review(shop, place.company, reader.account(), record.id, version, road);
  }

  Ok(installed)
}

/// The repository a copy came from moved on: its ref is read again, and where it stands past the pinned commit its
/// newest files are shared as a new version of the same item, which the copy then moves onto as any copy does.
pub(super) async fn share_newest(shop: &Shop, reader: &Reader, record: &Record) -> Result<(), Refused> {
  let Some(held) = row_of(record).cloned() else {
    return Ok(());
  };
  let source = Source {
    git_ref: (held.git_ref != DEFAULT_REF).then(|| held.git_ref.clone()),
    ..parse(&held.repository)?
  };
  let standing = admitted(shop, &source).await?;
  let Checkout { bundle, commit, .. } = checkout(shop, &source).await?;
  let catalogue = shop.catalogue(reader)?;

  looked_at(&catalogue, &record.id, &held, Some(commit.clone())).await?;

  if commit == held.commit {
    return Ok(());
  }

  if held.account != reader.account() {
    return Err(Refused::forbidden("only the account an item was installed for asks for its update"));
  }

  let previewed = outside::previewed(shop, &bundle, Some(&source.name)).await?;
  let named = outside::own_id(reader, &previewed);

  // A repository that renamed its plugin would share another item and leave this one's copy behind.
  if named != record.id {
    return Err(Refused::bad(format!("the repository now holds {named}, which is not {}", record.id)));
  }

  // What was once found in a public list is reviewed at every update, listed still or not.
  let listed = held.listed || standing.listed;
  let report = match listed {
    true => Some(judged(shop, reader, &source, &bundle, &previewed, None).await?),
    false => None,
  };
  let language = record.language.clone().unwrap_or_else(|| super::FALLBACK_LANGUAGE.to_owned());
  let version: String = commit.chars().take(12).collect();

  outside::share_own(shop, reader, bundle, &version, &language, Some(&source.name)).await?;

  if let Some(report) = report {
    review::write(&catalogue, &record.id, &version, "written", report).await;
  }

  pin(&catalogue, &record.id, &source, &commit, &held.account, listed).await
}

// What a look at the ref saw, noted on the row it was made of: nothing where the row is gone or pinned elsewhere
// since, and a look that answered nothing takes its moment alone.
async fn looked_at(
  catalogue: &Catalogue,
  id: &str,
  seen: &RepositoryRow,
  upstream: Option<String>,
) -> Result<(), Refused> {
  let (catalogue, id, seen) = (catalogue.clone(), id.to_owned(), seen.clone());

  view::blocking(move || {
    catalogue
      .note(&id, |record| {
        let Some(mut row) = row_of(record).cloned() else {
          return false;
        };

        if (&row.repository, &row.git_ref, &row.commit) != (&seen.repository, &seen.git_ref, &seen.commit) {
          return false;
        }

        row.checked_at = crate::records::now_ms() as i64;

        if let Some(upstream) = upstream {
          row.waiting = upstream != row.commit;
          row.upstream = upstream;
        }

        // The host's own now, or the row handed over again would undo what was seen.
        record.origin = Some(Sourced::own(Some(row)));
        true
      })
      .map_err(Refused::failed)
  })
  .await
}

// The rows now being looked at, so readers at once ask a repository once.
static LOOKING: LazyLock<Mutex<BTreeSet<PathBuf>>> = LazyLock::new(Mutex::default);

// Whether the row's look has fallen behind. A copy pinned to a commit is pinned: no ref is followed.
fn stale(row: &RepositoryRow, now: i64) -> bool {
  now - row.checked_at > LOOK_AFTER && !is_commit(&row.git_ref)
}

/// The looks upstream that have fallen behind made in the background, so no read waits on a repository.
pub fn look_behind(data_root: &Path, upstreams: &Upstreams, catalogue: &Catalogue, records: &[Record]) {
  let now = crate::records::now_ms() as i64;

  for record in records {
    let Some(row) = row_of(record).filter(|row| stale(row, now)).cloned() else {
      continue;
    };
    let claim = catalogue.root.join(&record.id);

    if !LOOKING.lock().unwrap_or_else(PoisonError::into_inner).insert(claim.clone()) {
      continue;
    }

    let (catalogue, id) = (catalogue.clone(), record.id.clone());
    let (base, scratch) = (upstreams.github.clone(), scratch(data_root));

    tokio::spawn(async move {
      let upstream = match parse(&row.repository) {
        Ok(source) => {
          let git_ref = (row.git_ref != DEFAULT_REF).then_some(row.git_ref.as_str());

          repository::looked(&base, &source.owner, &source.name, git_ref, &scratch)
            .await
            .map_err(|why| why.to_string())
        }
        Err(why) => Err(why.message),
      };
      let upstream = upstream
        .inspect_err(|why| eprintln!("catalogue: the upstream of {id} was not read: {why}"))
        .ok();

      if let Err(why) = looked_at(&catalogue, &id, &row, upstream).await {
        eprintln!("catalogue: the look of {id} was not kept: {}", why.message);
      }

      LOOKING.lock().unwrap_or_else(PoisonError::into_inner).remove(&claim);
    });
  }
}
