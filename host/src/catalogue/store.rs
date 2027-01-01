//! What the catalogue keeps beside the companies' records (docs/catalogue.md, 「The public lists on disk」): the
//! setting of the public lists, each list's file as last read and the pictures read off them, under
//! `tool-host/catalogue-store/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use bmo_pocket_client::catalogue::{CatalogueIndexList, CatalogueIndexes};
use serde::{Deserialize, Serialize};

use crate::files;
use crate::records::sha256_hex;

/// The folder under the host's own all of it stands in.
pub fn folder(data_root: &Path) -> PathBuf {
  data_root.join("tool-host").join("catalogue-store")
}

#[derive(Deserialize)]
struct Defaults {
  kept_bytes: u64,
  lists: Vec<CatalogueIndexList>,
}

// Read off the file built in, which the tests read too.
static DEFAULTS: LazyLock<Defaults> =
  LazyLock::new(|| toml::from_str(include_str!("lists.toml")).expect("the built-in lists.toml reads"));

/// The public lists an installation reads until it names its own.
pub fn default_lists() -> CatalogueIndexes {
  CatalogueIndexes {
    lists: DEFAULTS.lists.clone(),
    blocked: Vec::new(),
  }
}

/// A thing as the host's files hold it under `value`, none once the host removed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sourced<T> {
  pub value: Option<T>,
}

impl<T> Sourced<T> {
  pub fn own(value: Option<T>) -> Self {
    Self { value }
  }
}

fn verdicts(data_root: &Path, account: &str) -> PathBuf {
  folder(data_root).join("verdicts").join(account)
}

/// The report the account's review ruled a content by, the content named by the hash of what the review was handed.
pub fn verdict(data_root: &Path, account: &str, hash: &str) -> Result<Option<String>, String> {
  let unread = |why: String| format!("the kept verdict cannot be read: {why}");

  match fs::read_to_string(verdicts(data_root, account).join(format!("{hash}.json"))) {
    Ok(text) => serde_json::from_str(&text).map(Some).map_err(|why| unread(why.to_string())),
    Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
    Err(why) => Err(unread(why.to_string())),
  }
}

pub fn keep_verdict(data_root: &Path, account: &str, hash: &str, report: &str) -> Result<(), String> {
  let file = verdicts(data_root, account).join(format!("{hash}.json"));
  let text = serde_json::to_string(report).map_err(|why| why.to_string())?;

  files::write_whole(&file, text.as_bytes()).map_err(|why| format!("the verdict could not be kept: {why}"))
}

/// Every verdict kept for the account taken away.
pub fn forget_verdicts(data_root: &Path, account: &str) -> io::Result<()> {
  match fs::remove_dir_all(verdicts(data_root, account)) {
    Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
    _ => Ok(()),
  }
}

fn lists_file(data_root: &Path) -> PathBuf {
  folder(data_root).join("lists.json")
}

/// What the list setting holds, none where nothing was set; a file that does not read is an error, since what it
/// blocks is not known.
pub fn held_lists(data_root: &Path) -> Result<Option<Sourced<CatalogueIndexes>>, String> {
  match fs::read_to_string(lists_file(data_root)) {
    Ok(text) => serde_json::from_str(&text)
      .map(Some)
      .map_err(|why| format!("the setting of the public lists cannot be read: {why}")),
    Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
    Err(why) => Err(format!("the setting of the public lists cannot be read: {why}")),
  }
}

pub fn keep_lists(data_root: &Path, lists: &Sourced<CatalogueIndexes>) -> Result<(), String> {
  let text = serde_json::to_string_pretty(lists).map_err(|why| why.to_string())?;

  files::write_whole(&lists_file(data_root), text.as_bytes())
    .map_err(|why| format!("the setting of the public lists could not be kept: {why}"))
}

/// The lists in force: the setting's, else the default.
pub fn lists(data_root: &Path) -> Result<CatalogueIndexes, String> {
  Ok(held_lists(data_root)?.and_then(|held| held.value).unwrap_or_else(default_lists))
}

/// The host's own setting written, or forgotten for the default.
pub fn write_lists(data_root: &Path, asked: Option<&CatalogueIndexes>) -> Result<(), String> {
  keep_lists(data_root, &Sourced::own(asked.cloned()))
}

/// A list's file as last read, and when it was asked and read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadList {
  pub etag: String,
  pub body: String,
  pub asked_at: i64,
  pub read_at: i64,
  pub failure: String,
}

fn read_list_file(data_root: &Path, address: &str) -> PathBuf {
  folder(data_root).join("read").join(format!("{}.json", sha256_hex(address.as_bytes())))
}

/// The list at an address as last read; one never read, or whose file does not read, is empty.
pub fn read_list(data_root: &Path, address: &str) -> ReadList {
  fs::read_to_string(read_list_file(data_root, address))
    .ok()
    .and_then(|text| serde_json::from_str(&text).ok())
    .unwrap_or_default()
}

pub fn keep_read_list(data_root: &Path, address: &str, read: &ReadList) -> io::Result<()> {
  let text = serde_json::to_string(read)?;

  files::write_whole(&read_list_file(data_root, address), text.as_bytes())
}

fn pictures(data_root: &Path) -> PathBuf {
  folder(data_root).join("pictures")
}

/// Whether a word is a SHA-256 in lower-case hex, which alone becomes a path here.
pub fn is_hash(word: &str) -> bool {
  word.len() == 64 && word.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Keeps a picture and its type, drops the longest unread past the bound, and answers the hash it is read by.
pub fn keep_picture(data_root: &Path, kind: &str, bytes: &[u8]) -> io::Result<String> {
  let sha256 = sha256_hex(bytes);
  let file = pictures(data_root).join(&sha256);

  files::write_whole(&file.with_extension("type"), kind.as_bytes())?;
  files::write_whole(&file, bytes)?;

  if let Err(why) = trim_pictures(data_root, DEFAULTS.kept_bytes) {
    eprintln!("catalogue: the kept pictures were not trimmed: {why}");
  }

  Ok(sha256)
}

/// A kept picture's type and bytes, marked as read now.
pub fn picture(data_root: &Path, sha256: &str) -> Option<(String, Vec<u8>)> {
  if !is_hash(sha256) {
    return None;
  }

  let file = pictures(data_root).join(sha256);
  let kind = fs::read_to_string(file.with_extension("type")).ok()?;
  let bytes = fs::read(&file).ok()?;
  let touched = fs::File::options()
    .write(true)
    .open(&file)
    .and_then(|held| held.set_modified(SystemTime::now()));

  if let Err(why) = touched {
    eprintln!("catalogue: the reading of a kept picture was not marked: {why}");
  }

  Some((kind, bytes))
}

/// Drops the longest unread pictures until the rest hold at most `most` bytes.
pub fn trim_pictures(data_root: &Path, most: u64) -> io::Result<()> {
  let mut held = Vec::new();
  let mut bytes = 0;

  for entry in fs::read_dir(pictures(data_root))? {
    let path = entry?.path();

    if path.extension().is_some() {
      continue;
    }

    // One dropped beside this look is nothing to count.
    let Ok(metadata) = fs::metadata(&path) else {
      continue;
    };

    bytes += metadata.len();
    held.push((metadata.modified()?, metadata.len(), path));
  }

  held.sort();

  for (_, size, path) in held {
    if bytes <= most {
      break;
    }

    for file in [path.clone(), path.with_extension("type")] {
      match fs::remove_file(&file) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
        _ => {}
      }
    }

    bytes -= size;
  }

  Ok(())
}
