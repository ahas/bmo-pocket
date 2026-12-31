//! Who owns each shared plugin, kept as the owner relation of `pocket/plugin:<company>-<id>`: written from the
//! catalogue's records, asked where a listing is set.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::judge::{Judge, Reader};
use super::refused::Refused;
use super::{Record, every_catalogue, store};
use crate::account::subject_of;
use crate::chain::{Held, NAMESPACE, Unwritten};
use crate::files;

const KIND: &str = "pocket/plugin";

/// The object a plugin of a company stands on.
pub fn object(company: &str, id: &str) -> String {
  format!("{NAMESPACE}/plugin:{company}-{id}")
}

fn file(data_root: &Path) -> PathBuf {
  store::folder(data_root).join("owners.json")
}

// The owner last written of each object, so a change of hands alone asks the account service anything.
fn written(data_root: &Path) -> BTreeMap<String, String> {
  fs::read_to_string(file(data_root))
    .ok()
    .and_then(|text| serde_json::from_str(&text).ok())
    .unwrap_or_default()
}

// One owner written, and whoever else owned the object taken off.
async fn hand(judge: Judge<'_>, object: &str, owner: &str) -> Result<(), Unwritten> {
  let relations = judge.relations();
  let asked = json!({ "object": object, "relation": "owner" });
  let (status, said) = relations
    .send("POST", "/relations/subjects", &[], Some(&asked))
    .await
    .map_err(Unwritten::Later)?;

  if status != 200 {
    return Err(Unwritten::Later(format!("the account service answered {status} to the owners asked")));
  }

  let owners = said["subjects"].as_array().into_iter().flatten().filter_map(|one| one.as_str());

  for other in owners.filter(|other| *other != owner && other.starts_with("user:") && *other != "user:*") {
    let line = json!({ "subject": other, "relation": "owner", "object": object });
    let (status, _) = relations
      .send("DELETE", "/relations", &[], Some(&line))
      .await
      .map_err(Unwritten::Later)?;

    if !(200..300).contains(&status) {
      let why = format!("the account service answered {status} to taking {other} off {object}");

      return Err(Unwritten::Later(why));
    }
  }

  relations.write((owner, "owner", object)).await.map(|_| ())
}

/// The owner relation of every plugin standing, which the host owes the account service as it starts.
pub(crate) fn rows(data_root: &Path) -> Vec<(String, String, String)> {
  every_catalogue(data_root)
    .iter()
    .flat_map(|catalogue| {
      catalogue.list().into_iter().filter_map(|record| {
        let owner = subject_of(&record.owner)?;

        Some((owner, "owner".to_owned(), object(&catalogue.company, &record.id)))
      })
    })
    .collect()
}

/// Each record's owner written as the owner of its plugin where it changed. What cannot be written for now is said
/// and left to the next reading; a write the account service refused is said once and kept as asked.
pub(super) async fn file_owners(judge: Judge<'_>, data_root: &Path, company: &str, records: &[Record]) {
  let mut known = written(data_root);
  let mut changed = false;

  for record in records {
    let Some(owner) = subject_of(&record.owner) else { continue };
    let object = object(company, &record.id);

    if known.get(&object) == Some(&owner) {
      continue;
    }

    if let Err(unwritten) = hand(judge, &object, &owner).await {
      let again = matches!(unwritten, Unwritten::Later(_));

      eprintln!("catalogue: the owner of {} was not filed: {}", record.id, unwritten.said());

      if again {
        continue;
      }
    }

    known.insert(object, owner);
    changed = true;
  }

  if changed
    && let Ok(text) = serde_json::to_string(&known)
    && let Err(why) = files::write_whole(&file(data_root), text.as_bytes())
  {
    eprintln!("catalogue: the owners written were not kept: {why}");
  }
}

/// Those of the plugins whose listing the reader sets; none where the account service does not answer.
pub(super) async fn editable(judge: Judge<'_>, reader: &Reader, records: &[Record]) -> BTreeSet<String> {
  let company = reader.company();
  let held = judge.relations().held_of(&format!("user:{}", reader.person()), "editor", KIND).await;

  match held {
    Ok(held) => records
      .iter()
      .filter(|record| match &held {
        Held::Every => true,
        Held::Only(ids) => ids.contains(&format!("{company}-{}", record.id)),
      })
      .map(|record| record.id.clone())
      .collect(),
    Err(why) => {
      eprintln!("catalogue: {why}");
      BTreeSet::new()
    }
  }
}

/// Refuses the reader who does not set the plugin's listing, and where that could not be asked.
pub(super) async fn may_edit(judge: Judge<'_>, reader: &Reader, id: &str) -> Result<(), Refused> {
  let object = object(&reader.company().to_string(), id);
  let held = judge.relations().holds(&format!("user:{}", reader.person()), "editor", &object).await;

  match held {
    Ok(true) => Ok(()),
    Ok(false) => Err(Refused::forbidden(format!("the listing of {id} is not the person's to set"))),
    Err(why) => {
      eprintln!("catalogue: {why}");
      Err(Refused::unchecked())
    }
  }
}
