//! The review a shared version is handed to, and what it says (docs/catalogue.md, 「The review」). The host writes
//! what a review is handed; the receiver asks a model.

use std::collections::BTreeMap;

use bmo_pocket_client::catalogue::{CatalogueReviewRoad, ReviewRunRequest};
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};

use super::refused::Refused;
use super::shop::Shop;
use super::view::{self, MCP, MEMORY_PACK, PERSONA, SKILL, SYSTEM_PROMPT, VOICE};
use super::{Catalogue, Part, Permissions, Record};

// How many of a version's items are reviewed at once.
const REVIEWS_AT_ONCE: usize = 3;

const MEMORY_FILE: &str = "memory.toml";

/// What a shared item's review is handed: a first line naming its kind, what it asks for beyond its own folders, how
/// many lessons its memory pack leaves in its receivers' agents' brains, then each file of its source under a line
/// naming its path.
pub fn review_input(kind: &str, asks: &Permissions, lessons: usize, files: &Value) -> String {
  let named = |list: &[String]| if list.is_empty() { "none".to_owned() } else { list.join(", ") };
  let (first, whose) = match kind {
    SKILL => ("The item is a skill: instructions an agent's program reads.", "skill"),
    MCP => ("The item is an MCP server: a server an agent's program reaches as tools.", "server"),
    PERSONA => (
      "The item is a persona: an agent's character, worn by an agent of whoever installs it once they choose it, and taken away with their copy.",
      "persona",
    ),
    SYSTEM_PROMPT => (
      "The item is a system prompt: words added to the installer's own instruction layer while their copy stands.",
      "prompt",
    ),
    VOICE => (
      "The item is a voice: how it is read, and where the recording it is made from is fetched from, spoken for whoever installs it and removed with their copy.",
      "voice",
    ),
    MEMORY_PACK => (
      "The item is a memory pack: lessons stood in the brains of whoever installs it, and let go with their copy.",
      "pack",
    ),
    _ => (
      "The item is an app: a personal tool built and run on each receiver's PC.",
      "app's manifest",
    ),
  };
  let pack = match lessons {
    0 => "It carries no memory pack.".to_owned(),
    count => format!(
      "Its memory pack, memory.toml, leaves {count} lesson{} in the brain of every agent a receiver owns.",
      if count == 1 { "" } else { "s" }
    ),
  };
  let mut input = format!(
    "{first}\nThe {whose} asks for the network at: {}.\nIt asks to be handed the secrets: {}.\n{pack}\n",
    named(&asks.network),
    named(&asks.secrets)
  );

  for (path, text) in files.as_object().into_iter().flatten() {
    input.push_str(&format!("\n=== {path} ===\n{}\n", text.as_str().unwrap_or_default()));
  }

  input
}

// A part's files by their paths inside its folder, the whole bundle where it is the bundle.
fn files_of(part: &Part, bundle: &BTreeMap<String, String>) -> BTreeMap<String, String> {
  if part.path.is_empty() {
    return bundle.clone();
  }

  bundle
    .iter()
    .filter_map(|(path, text)| {
      let inner = path.strip_prefix(&part.path)?.strip_prefix('/')?;

      Some((inner.to_owned(), text.clone()))
    })
    .collect()
}

/// A version's source as each item's review is handed it, by heading: the whole where the version holds one item;
/// else each item its own folder, and the memory pack, which stands in no item's folder, on its own.
pub fn review_inputs(
  parts: &[Part],
  asks: &Permissions,
  lessons: usize,
  files: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
  if let [only] = parts {
    return vec![(only.name.clone(), review_input(&only.kind, asks, lessons, &json!(files)))];
  }

  let mut inputs: Vec<(String, String)> = parts
    .iter()
    .map(|part| {
      let files = json!(files_of(part, files));

      (
        format!("{} {}", part.kind, part.name),
        review_input(&part.kind, &part.permissions, 0, &files),
      )
    })
    .collect();

  if lessons > 0 {
    let pack: BTreeMap<&String, &String> = files.iter().filter(|(path, _)| *path == MEMORY_FILE).collect();

    inputs.push((
      MEMORY_PACK.to_owned(),
      review_input(MEMORY_PACK, &Permissions::default(), lessons, &json!(pack)),
    ));
  }

  inputs
}

/// The reports as one, each under its heading where there are several; failed where any one was.
pub(super) fn joined(reports: Vec<(String, Result<String, String>)>) -> Result<String, String> {
  if let [(_, only)] = reports.as_slice() {
    return only.clone();
  }

  let failed = reports.iter().any(|(_, report)| report.is_err());
  let joined = reports
    .into_iter()
    .map(|(heading, report)| format!("## {heading}\n\n{}", report.unwrap_or_else(|why| why)))
    .collect::<Vec<_>>()
    .join("\n\n");

  if failed { Err(joined) } else { Ok(joined) }
}

// What one version's review is asked of.
struct Asked {
  company: i64,
  account: String,
  id: String,
  version: String,
  road: Option<CatalogueReviewRoad>,
}

async fn reviewed(shop: &Shop, catalogue: &Catalogue, asked: &Asked) -> Result<String, String> {
  let said = |why: Refused| why.message;
  let (kept, id, version) = (catalogue.clone(), asked.id.clone(), asked.version.clone());
  let (record, source): (Record, Value) = view::blocking(move || {
    let record = kept
      .get(&id)
      .ok_or_else(|| Refused::not_found(format!("the catalogue holds no app {id}")))?;
    let source = kept.source(&id, Some(&version)).map_err(Refused::app)?;

    Ok((record, source))
  })
  .await
  .map_err(said)?;
  let files = serde_json::from_value(source["files"].clone())
    .map_err(|why| format!("the source does not read: {why}"))?;
  let shared = record
    .versions
    .iter()
    .find(|one| one.version == asked.version)
    .ok_or_else(|| format!("the app {} has no version {}", asked.id, asked.version))?;
  let inputs = review_inputs(&shared.parts, &shared.permissions, shared.memories.len(), &files);
  let reports = run(shop, &asked.account, asked.road.as_ref(), inputs).await.map_err(said)?;

  joined(reports)
}

/// Each input reviewed by the receiver, its report or why none came back under its heading.
pub(super) async fn run(
  shop: &Shop,
  account: &str,
  road: Option<&CatalogueReviewRoad>,
  inputs: Vec<(String, String)>,
) -> Result<Vec<(String, Result<String, String>)>, Refused> {
  let receiver = shop.receiver()?;
  let receiver = &receiver;

  Ok(
    stream::iter(inputs)
      .map(|(heading, input)| async move {
        let asked = ReviewRunRequest {
          account: Some(account.to_owned()),
          road: road.cloned(),
          input,
        };
        let report = receiver.review_run(&asked).await;

        (heading, report.map(|run| run.report).map_err(|why| why.message))
      })
      .buffered(REVIEWS_AT_ONCE)
      .collect()
      .await,
  )
}

/// Whether a report's last line says the item is installed.
pub(super) fn installs(report: &str) -> bool {
  let last = report.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();

  last.replace(['*', '_', '`'], "").trim().eq_ignore_ascii_case("verdict: install")
}

/// A report written onto a version; a failure is said, and the install it stands beside goes on.
pub(super) async fn write(
  catalogue: &Catalogue,
  id: &str,
  version: &str,
  state: &'static str,
  report: String,
) {
  let (catalogue, app, held) = (catalogue.clone(), id.to_owned(), version.to_owned());
  let written = view::blocking(move || {
    super::review(&catalogue, &app, &held, state, &report).map_err(Refused::app).map(|_| ())
  })
  .await;

  if let Err(why) = written {
    eprintln!("catalogue: the review of {id} {version} was not written: {}", why.message);
  }
}

/// The review asked once a version is kept, in the background, its report written onto the version: each item it
/// holds reviewed on its own, the report failed where any one was.
pub(super) fn spawn_review(
  shop: &Shop,
  company: i64,
  account: String,
  id: String,
  version: String,
  road: Option<CatalogueReviewRoad>,
) {
  let shop = shop.clone();
  let asked = Asked {
    company,
    account,
    id,
    version,
    road,
  };

  tokio::spawn(async move {
    let catalogue = match Catalogue::of(shop.data_root(), &asked.company.to_string()) {
      Ok(catalogue) => catalogue,
      Err(why) => return eprintln!("catalogue: {why}"),
    };
    let (state, report) = match reviewed(&shop, &catalogue, &asked).await {
      Ok(report) => ("written", report),
      Err(why) => ("failed", why),
    };

    write(&catalogue, &asked.id, &asked.version, state, report).await;
  });
}
