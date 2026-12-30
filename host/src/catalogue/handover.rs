//! The origins and the list setting kept elsewhere so far, taken into the catalogue as they are handed over again
//! and again (docs/catalogue.md, 「The handover」): a row is taken where the host holds none or one handed over, the
//! host's own stands unless the row changed since it was last handed, what the host removed stays removed, and
//! nothing is deleted.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bmo_pocket_client::catalogue::{
  CatalogueHandover, CatalogueHandoverAnswer, CatalogueIndexes, Handed, HandoverCounts, RegistryRow,
  RepositoryRow,
};
use serde::Serialize;

use super::store::{self, Sourced};
use super::{Catalogue, Record};
use crate::files;

// What tells one install from another: the fields a look upstream moves are left out.
trait Install: Clone + PartialEq {
  fn settled(&self) -> Self;

  fn same(&self, other: &Self) -> bool {
    self.settled() == other.settled()
  }

  fn of(record: &mut Record) -> &mut Option<Sourced<Self>>;
}

impl Install for RepositoryRow {
  fn settled(&self) -> Self {
    Self {
      checked_at: 0,
      upstream: String::new(),
      waiting: false,
      ..self.clone()
    }
  }

  fn of(record: &mut Record) -> &mut Option<Sourced<Self>> {
    &mut record.origin
  }
}

impl Install for RegistryRow {
  fn settled(&self) -> Self {
    Self {
      checked_at: 0,
      upstream: String::new(),
      waiting: false,
      ..self.clone()
    }
  }

  fn of(record: &mut Record) -> &mut Option<Sourced<Self>> {
    &mut record.registry_origin
  }
}

// What a row came to against what the record holds.
enum Outcome {
  Held,
  Kept,
}

// The record's origin set by the row where it may be, saying so where a changed row meets the host's own.
fn settle<T: Install>(held: &mut Option<Sourced<T>>, row: &T, last: Option<&T>, what: &str) -> Outcome {
  let changed = last.is_none_or(|last| !last.same(row));

  match held {
    None => *held = Some(Sourced::taken(row.clone())),
    Some(own) if own.handed => *held = Some(Sourced::taken(row.clone())),
    Some(own) => match &own.value {
      Some(value) if value.same(row) => {}
      Some(_) if changed && last.is_some() => {
        eprintln!("catalogue: {what} changed where it was kept before and is taken over the host's own");
        *held = Some(Sourced::taken(row.clone()));
      }
      value => {
        if changed {
          let state = if value.is_some() { "the host's own stands" } else { "it stays removed" };

          eprintln!("catalogue: {what} was handed over differing from the host's, and {state}");
        }

        return Outcome::Kept;
      }
    },
  }

  Outcome::Held
}

fn rows_of<T: Install>(
  data_root: &Path,
  rows: &[Handed<T>],
  last: &[Handed<T>],
  kind: &str,
) -> Result<HandoverCounts, String> {
  let mut counts = HandoverCounts {
    given: rows.len() as u64,
    ..HandoverCounts::default()
  };
  let last: BTreeMap<(i64, &str), &T> =
    last.iter().map(|one| ((one.company, one.item.as_str()), &one.row)).collect();

  for one in rows {
    let catalogue = Catalogue::of(data_root, &one.company.to_string())?;
    let _locked = catalogue.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
    let Some(mut record) = catalogue.get(&one.item) else {
      counts.missing += 1;
      continue;
    };
    let before = T::of(&mut record).clone();
    let what = format!("the {kind} origin of {} of company {}", one.item, one.company);
    let previous = last.get(&(one.company, one.item.as_str())).copied();

    match settle(T::of(&mut record), &one.row, previous, &what) {
      Outcome::Held => counts.held += 1,
      Outcome::Kept => counts.kept += 1,
    }

    if *T::of(&mut record) != before {
      catalogue.put(&mut record)?;
    }
  }

  Ok(counts)
}

// The rows handed before with those handed now laid over them, so a handover of fewer deletes nothing.
fn merged<T: Clone>(last: &[Handed<T>], rows: &[Handed<T>]) -> Vec<Handed<T>> {
  let mut all: BTreeMap<(i64, String), Handed<T>> = BTreeMap::new();

  for one in last.iter().chain(rows) {
    all.insert((one.company, one.item.clone()), one.clone());
  }

  all.into_values().collect()
}

// The host's own list setting with what changed where it was kept before since it was last handed: a list or a block
// added or switched there is taken, one dropped there is dropped, and one the host removed stays removed.
fn with_changes(
  own: &CatalogueIndexes,
  last: &CatalogueIndexes,
  asked: &CatalogueIndexes,
) -> CatalogueIndexes {
  let mut merged = own.clone();

  for list in asked.lists.iter().filter(|list| !last.lists.contains(list)) {
    match merged.lists.iter_mut().find(|held| held.address == list.address) {
      Some(held) => *held = list.clone(),
      None => merged.lists.push(list.clone()),
    }
  }

  merged.lists.retain(|held| {
    asked.lists.iter().any(|list| list.address == held.address)
      || !last.lists.iter().any(|list| list.address == held.address)
  });

  for one in asked.blocked.iter().filter(|one| !last.blocked.contains(one)) {
    if !merged.blocked.contains(one) {
      merged.blocked.push(one.clone());
    }
  }

  merged
    .blocked
    .retain(|held| asked.blocked.contains(held) || !last.blocked.contains(held));
  merged
}

fn lists_of(
  data_root: &Path,
  asked: Option<&CatalogueIndexes>,
  last: Option<&CatalogueIndexes>,
) -> Result<HandoverCounts, String> {
  let Some(asked) = asked else {
    if last.is_some() {
      eprintln!("catalogue: no list setting is handed over any more; the one taken stands");
    }

    return Ok(HandoverCounts::default());
  };
  let held = store::held_lists(data_root)?;
  let next = match &held {
    Some(own) if !own.handed => {
      let own = own.value.clone().unwrap_or_else(store::default_lists);

      match last {
        Some(last) if last != asked => {
          eprintln!("catalogue: the list setting changed where it was kept before; its changes are taken");
          Sourced::own(Some(with_changes(&own, last, asked)))
        }
        _ => {
          if last.is_none() && own != *asked {
            eprintln!("catalogue: the list setting handed over differs, and the host's own stands");
          }

          held.clone().unwrap_or_else(|| Sourced::own(Some(own)))
        }
      }
    }
    _ => Sourced::taken(asked.clone()),
  };

  if held.as_ref() != Some(&next) {
    store::keep_lists(data_root, &next)?;
  }

  let stands = next.value.as_ref() == Some(asked);

  Ok(HandoverCounts {
    given: 1,
    held: u64::from(stands),
    kept: u64::from(!stands),
    missing: 0,
  })
}

fn file(data_root: &Path) -> PathBuf {
  store::folder(data_root).join("handed-over.json")
}

fn last_handed(data_root: &Path) -> Result<CatalogueHandover, String> {
  let unread = |why: String| format!("what was handed over before cannot be read: {why}");

  match fs::read_to_string(file(data_root)) {
    Ok(text) => serde_json::from_str(&text).map_err(|why| unread(why.to_string())),
    Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(CatalogueHandover::default()),
    Err(why) => Err(unread(why.to_string())),
  }
}

fn keep<T: Serialize>(file: &Path, value: &T) -> Result<(), String> {
  let text = serde_json::to_string_pretty(value).map_err(|why| why.to_string())?;

  files::write_whole(file, text.as_bytes()).map_err(|why| format!("the handover could not be kept: {why}"))
}

/// Takes what is handed over and keeps it as received, answering what became of each kind.
pub fn take(data_root: &Path, handed: &CatalogueHandover) -> Result<CatalogueHandoverAnswer, String> {
  // One handover at a time, so none reads what another is writing as handed before.
  let _locked = files::lock(&store::folder(data_root), "handover.lock")
    .map_err(|why| format!("the handover could not be locked: {why}"))?;
  let last = last_handed(data_root)?;
  let answer = CatalogueHandoverAnswer {
    github: rows_of(data_root, &handed.github, &last.github, "repository")?,
    registry: rows_of(data_root, &handed.registry, &last.registry, "registry")?,
    indexes: lists_of(data_root, handed.indexes.as_ref(), last.indexes.as_ref())?,
  };
  let received = CatalogueHandover {
    github: merged(&last.github, &handed.github),
    registry: merged(&last.registry, &handed.registry),
    indexes: handed.indexes.clone().or_else(|| last.indexes.clone()),
  };

  if received != last {
    keep(&file(data_root), &received)?;
  }

  Ok(answer)
}
