//! A company's catalogue of the plugins its people share (docs/catalogue.md), each holding personal apps, skills, MCP
//! servers, personas, system prompts, voices or a memory pack. Under `tool-host/catalogue/<company>/` stand one record
//! a plugin, the source bundle of each version shared and the moment each reader last looked; each change is made
//! under the catalogue's lock and each file written whole. The host's call path reads none of it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::{fs, io};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bmo_pocket_client::catalogue::{RegistryRow, RepositoryRow};
use bmo_tool::manifest::{APP_KEY_MOST, AppPart, LOCALES, MANIFEST, Text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::chain::Chain;
use crate::files::{self, Locked};
use crate::records::{now_ms, sha256_hex};
use crate::registry::{owner_name, version_name};

mod builtins_view;
mod bundle;
pub mod copies;
mod foreign;
pub mod github;
pub mod index;
pub mod judge;
pub mod keep;
pub(crate) mod listing;
mod outside;
pub(crate) mod owners;
pub(crate) mod picture;
pub mod public;
pub mod public_lists;
pub mod publish;
pub mod receiver;
pub mod refused;
pub mod registries;
pub mod repository;
pub mod review;
pub(crate) mod settings;
pub mod sharing;
pub mod shop;
pub mod store;
pub(crate) mod succession;
pub mod texts;
pub mod upstreams;
pub mod view;
mod voice;

pub(crate) use bundle::front_matter_description;
pub use bundle::{LeftOut, McpFile, PackedMemory, Part, PartTool, ServerPart, read_memory_pack};
use bundle::{Plugin, language_faults, read_plugin};
pub use listing::{LISTING_CATEGORIES, Links, Listing, ListingEdit, ListingIcon};
use picture::Files;
pub use picture::{Picture, PictureType};
pub use voice::{PartVoice, PartVoiceFile};

/// The folder under the host's own the companies' catalogues stand in, one each.
const CATALOGUE: &str = "catalogue";

/// The most bytes a source bundle's files hold together.
pub const BUNDLE_MOST: usize = 8 * 1024 * 1024;

/// A source bundle: every file of the app's folder by its path, as text, and beside them the PNG and JPEG files a
/// manifest may name, each in base64 (docs/catalogue.md, 「A source bundle」).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
  pub files: BTreeMap<String, String>,
  /// None where the bundle was kept as text alone.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub pictures: Option<BTreeMap<String, String>>,
}

/// What a version's manifest asks for beyond the app's own folders.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
  #[serde(default)]
  pub network: Vec<String>,
  #[serde(default)]
  pub secrets: Vec<String>,
}

/// The automatic review of a version: pending until written, written with its report, or failed with why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
  pub state: String,
  #[serde(default)]
  pub report: Option<String>,
  #[serde(default)]
  pub at: Option<u64>,
}

/// Whether a head must approve a version before anybody installs it, and who did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
  pub required: bool,
  #[serde(default)]
  pub by: Option<String>,
  #[serde(default)]
  pub at: Option<u64>,
}

/// One version shared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
  pub version: String,
  pub source_hash: String,
  /// What all its parts ask for together.
  pub permissions: Permissions,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub parts: Vec<Part>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub left_out: Vec<LeftOut>,
  /// Whether `parts` was made up as the record was read, so it is not written back.
  #[serde(skip)]
  filled: bool,
  /// The lessons its memory pack leaves with whoever has it, none where it carries no pack.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub memories: Vec<PackedMemory>,
  /// Its extension manifest as read, none where it carries none (docs/catalogue.md, 「The extension manifest」).
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub extension: Option<crate::extension::Extension>,
  pub shared_at: u64,
  pub review: Review,
  pub approval: Approval,
}

/// A receiver's copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
  pub version: String,
  pub how: String,
  pub at: u64,
}

/// The request to make an app a platform app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Promotion {
  pub by: String,
  pub at: u64,
  #[serde(default)]
  pub note: String,
}

/// The file at a bundle's root that names its kind, by kind (docs/catalogue.md, 「Kinds」). A memory pack standing
/// alone is the `memory-pack` kind and names itself by `MEMORY_PACK` alone, so it stands in no row of these.
pub const KIND_FILES: [(&str, &str); 6] = [
  ("app", MANIFEST),
  ("skill", SKILL),
  ("mcp", MCP),
  ("persona", PERSONA),
  ("system-prompt", PROMPT),
  ("voice", VOICE),
];

/// A skill's file, its front matter and its body.
pub const SKILL: &str = "SKILL.md";

/// An MCP server's declaration.
pub const MCP: &str = "mcp.toml";

/// A persona piece: an agent's character, written to stand in the persona of whoever holds the item.
pub const PERSONA: &str = "persona.md";

/// A system prompt piece: an instruction an agent is given, written to stand in the prompt of whoever holds the item.
pub const PROMPT: &str = "prompt.md";

/// A voice an agent can speak with: how it is read and where its files are fetched from.
pub const VOICE: &str = "voice.toml";

/// The kind a bundle of `MEMORY_PACK` alone is (docs/catalogue.md, 「Kinds」).
pub const MEMORY_PACK_KIND: &str = "memory-pack";

/// The memory pack any kind may carry beside its kind file, and the whole of a `MEMORY_PACK_KIND` item
/// (docs/catalogue.md, 「Kinds」).
pub const MEMORY_PACK: &str = "memory.toml";

/// The language a plain text is read in where neither the item nor its share names one.
pub const FALLBACK_LANGUAGE: &str = "en";

fn app_kind() -> String {
  "app".to_owned()
}

/// An app's record (docs/catalogue.md, 「An app's record」).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
  pub id: String,
  #[serde(default = "app_kind")]
  pub kind: String,
  pub key: String,
  pub name: String,
  pub title: String,
  pub description: String,
  /// The maker's language, the one `title` and `description` are written in.
  #[serde(default)]
  pub language: Option<String>,
  #[serde(default)]
  pub titles: BTreeMap<String, String>,
  #[serde(default)]
  pub descriptions: BTreeMap<String, String>,
  /// The locales whose text a translation wrote.
  #[serde(default)]
  pub machine: BTreeSet<String>,
  #[serde(default)]
  pub listing: Listing,
  /// The items of the name, description and listing the publisher set, which no version's manifest writes over.
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub listed: BTreeSet<String>,
  pub maker: String,
  pub owner: String,
  pub unit: String,
  pub targets: Value,
  pub versions: Vec<Version>,
  #[serde(default)]
  pub withdrawn: Option<u64>,
  #[serde(default)]
  pub installs: BTreeMap<String, Install>,
  #[serde(default)]
  pub promotion: Option<Promotion>,
  /// The GitHub repository the plugin was installed from, none where it came from none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub origin: Option<store::Sourced<RepositoryRow>>,
  /// The outside registry the plugin was installed from, none where it came from none.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub registry_origin: Option<store::Sourced<RegistryRow>>,
  pub shared_at: u64,
  pub updated_at: u64,
}

impl Record {
  fn version(&self, version: Option<&str>) -> Result<&Version, String> {
    match version {
      Some(name) => self
        .versions
        .iter()
        .find(|one| one.version == name)
        .ok_or_else(|| format!("the app {} has no version {name}", self.id)),
      None => self.versions.last().ok_or_else(|| format!("the app {} has no version", self.id)),
    }
  }

  // A version kept before parts stood holds the one item its record names.
  fn fill_parts(mut self) -> Self {
    let language = self.language.clone().unwrap_or_else(|| FALLBACK_LANGUAGE.to_owned());
    let texts = |by_locale: &BTreeMap<String, String>, one: &str| {
      if by_locale.is_empty() {
        BTreeMap::from([(language.clone(), one.to_owned())])
      } else {
        by_locale.clone()
      }
    };
    let titles = texts(&self.titles, &self.title);
    let descriptions = texts(&self.descriptions, &self.description);

    for version in self.versions.iter_mut().filter(|version| version.parts.is_empty()) {
      version.filled = true;
      version.parts = vec![Part {
        kind: self.kind.clone(),
        name: self.name.clone(),
        path: String::new(),
        titles: titles.clone(),
        descriptions: descriptions.clone(),
        permissions: version.permissions.clone(),
        tools: Vec::new(),
        hooks: Vec::new(),
        voice: None,
      }];
    }

    self
  }

  // Why the parts cannot follow the versions shared: an app's and an MCP server's name is placed on the PC as the one
  // it first was.
  fn swap_fault(&self, parts: &[Part]) -> Option<String> {
    let on_pc = |kind: &str| matches!(kind, "app" | "mcp");

    parts.iter().filter(|part| on_pc(&part.kind)).find_map(|part| {
      let before = self
        .versions
        .iter()
        .flat_map(|version| &version.parts)
        .find(|one| one.name == part.name && on_pc(&one.kind) && one.kind != part.kind)?;

      Some(format!(
        "{} of the app {} is shared as {}, never as {}",
        part.name, self.id, before.kind, part.kind
      ))
    })
  }

  // `title` and `description` set again from the text by locale: the maker's language's, else the first held.
  fn settle_text(&mut self) {
    let language = self.language.clone().unwrap_or_else(|| FALLBACK_LANGUAGE.to_owned());
    let pick =
      |texts: &BTreeMap<String, String>| texts.get(&language).or_else(|| texts.values().next()).cloned();

    if let Some(title) = pick(&self.titles) {
      self.title = title;
    }

    if let Some(description) = pick(&self.descriptions) {
      self.description = description;
    }
  }

  fn version_mut(&mut self, version: &str) -> Result<&mut Version, String> {
    let id = self.id.clone();

    self
      .versions
      .iter_mut()
      .find(|one| one.version == version)
      .ok_or_else(|| format!("the app {id} has no version {version}"))
  }
}

// The record a file holds, where one reads.
fn read_record(file: &Path) -> Option<Record> {
  serde_json::from_str::<Record>(&fs::read_to_string(file).ok()?)
    .ok()
    .map(Record::fill_parts)
}

/// The hash a share records of a bundle (docs/catalogue.md, 「The source hash」): the SHA-256 of its files in the byte
/// order of their paths, each its path, a zero byte, its length in decimal, a zero byte and its bytes.
pub fn source_hash(files: &BTreeMap<String, String>) -> String {
  let mut hasher = Sha256::new();

  for (path, text) in files {
    hasher.update(path.as_bytes());
    hasher.update([0]);
    hasher.update(text.len().to_string().as_bytes());
    hasher.update([0]);
    hasher.update(text.as_bytes());
  }

  format!("{:x}", hasher.finalize())
}

/// The key a shared app stands under on the delegation chain (docs/catalogue.md, 「The app on the delegation
/// chain」): `shared-<company>-<maker>-<name>`, the name's `_` written `-`, or its hash's first twelve hex digits where
/// that would be longer than an app key holds.
pub fn app_key(company: &str, maker: &str, name: &str) -> String {
  let lower = |text: &str| text.to_ascii_lowercase().replace('_', "-");
  let whole = format!("shared-{}-{}-{}", lower(company), lower(maker), lower(name));

  if whole.len() <= APP_KEY_MOST {
    return whole;
  }

  let digest = sha256_hex(name.as_bytes());

  format!("shared-{}-{}-{}", lower(company), lower(maker), &digest[..12])
}

// A path inside a folder, made of folder and file names alone, so it never climbs out.
fn inside(path: &str) -> bool {
  !path.is_empty() && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

// An app's or an MCP server's name: a lower-case letter, then lower-case letters, digits and `_`.
fn app_name(name: &str) -> bool {
  name.chars().next().is_some_and(|first| first.is_ascii_lowercase())
    && name.chars().all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '_')
}

/// A skill's name: a lower-case letter, then lower-case letters, digits and `-`, at most 64.
pub fn skill_name(name: &str) -> bool {
  name.len() <= 64
    && name.chars().next().is_some_and(|first| first.is_ascii_lowercase())
    && name.chars().all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-')
}

/// One company's catalogue.
#[derive(Clone, Debug)]
pub struct Catalogue {
  pub root: PathBuf,
  pub company: String,
}

/// The folder every company's catalogue stands in under the data root.
pub fn catalogues(data_root: &Path) -> PathBuf {
  data_root.join("tool-host").join(CATALOGUE)
}

impl Catalogue {
  /// The company's catalogue under the data root; a company's name is a unit's, letters, digits, `-` and `_`.
  pub fn of(data_root: &Path, company: &str) -> Result<Self, String> {
    if !owner_name(company) {
      return Err(format!("{company:?} is no company's name"));
    }

    Ok(Self {
      root: catalogues(data_root).join(company),
      company: company.to_owned(),
    })
  }

  fn record_file(&self, id: &str) -> PathBuf {
    self.root.join("apps").join(format!("{id}.json"))
  }

  fn source_file(&self, id: &str, version: &str) -> PathBuf {
    self.root.join("sources").join(id).join(format!("{version}.json"))
  }

  fn pictures_folder(&self, id: &str) -> PathBuf {
    self.root.join("pictures").join(id)
  }

  fn seen_file(&self, account: &str) -> PathBuf {
    self.root.join("seen").join(format!("{account}.json"))
  }

  /// The catalogue's lock, waited for: every change to it is made under it.
  pub fn lock(&self) -> io::Result<Locked> {
    files::lock(&self.root, "catalogue.lock")
  }

  /// The app's record, where one reads.
  pub fn get(&self, id: &str) -> Option<Record> {
    if !owner_name(id) {
      return None;
    }

    read_record(&self.record_file(id))
  }

  fn must(&self, id: &str) -> Result<Record, String> {
    self
      .get(id)
      .ok_or_else(|| format!("the catalogue of {} holds no app {id}", self.company))
  }

  fn put(&self, record: &mut Record) -> Result<(), String> {
    record.updated_at = now_ms();
    self.write(record)
  }

  fn write(&self, record: &Record) -> Result<(), String> {
    let mut kept = record.clone();

    for version in kept.versions.iter_mut().filter(|version| version.filled) {
      version.parts.clear();
    }

    let text = serde_json::to_string_pretty(&kept).map_err(|why| why.to_string())?;

    files::write_whole(&self.record_file(&record.id), text.as_bytes())
      .map_err(|why| format!("the app {} could not be written: {why}", record.id))
  }

  /// Every app's record, by id.
  pub fn list(&self) -> Vec<Record> {
    let mut files: Vec<PathBuf> = fs::read_dir(self.root.join("apps"))
      .into_iter()
      .flatten()
      .flatten()
      .map(|entry| entry.path())
      .filter(|path| {
        path.extension().is_some_and(|extension| extension == "json")
          && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
      })
      .collect();

    files.sort();
    files.iter().filter_map(|file| read_record(file)).collect()
  }

  // What the host noted of an app, written without counting as a change to it, where `note` says it noted anything.
  fn note(&self, id: &str, note: impl FnOnce(&mut Record) -> bool) -> Result<(), String> {
    let _locked = self.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
    let mut record = self.must(id)?;

    if note(&mut record) { self.write(&record) } else { Ok(()) }
  }

  // One change to an app's record, made under the lock and written whole.
  fn change(
    &self,
    id: &str,
    change: impl FnOnce(&mut Record) -> Result<(), String>,
  ) -> Result<Record, String> {
    let _locked = self.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
    let mut record = self.must(id)?;

    change(&mut record)?;
    self.put(&mut record)?;
    Ok(record)
  }

  /// The reader's seen mark forgotten, as their account is deleted for good; none standing is forgotten already.
  pub fn forget_seen(&self, account: &str) -> Result<(), String> {
    if !owner_name(account) {
      return Err(format!("{account:?} is no account's name"));
    }
    match fs::remove_file(self.seen_file(account)) {
      Err(why) if why.kind() != io::ErrorKind::NotFound => {
        Err(format!("the seen mark could not be forgotten: {why}"))
      }
      _ => Ok(()),
    }
  }

  /// The moment the reader last looked at what was shared with them, where they did.
  pub fn seen_at(&self, account: &str) -> Option<u64> {
    let text = fs::read_to_string(self.seen_file(account)).ok()?;

    serde_json::from_str::<Value>(&text).ok()?["at"].as_u64()
  }

  /// The reader's looking kept as now.
  pub fn seen(&self, account: &str) -> Result<u64, String> {
    if !owner_name(account) {
      return Err(format!("{account:?} is no account's name"));
    }

    let at = now_ms();

    files::write_whole(&self.seen_file(account), json!({ "at": at }).to_string().as_bytes())
      .map_err(|why| format!("the reader's looking could not be kept: {why}"))?;
    Ok(at)
  }

  /// One picture of an app's listing, `{type, data}`, its bytes in base64; a hash the listing does not name is
  /// refused.
  pub fn picture(&self, id: &str, sha256: &str) -> Result<Value, String> {
    let record = self.must(id)?;
    let named = record
      .listing
      .kept_pictures()
      .find(|picture| picture.sha256 == sha256)
      .ok_or_else(|| format!("picture-missing: the listing of {id} holds no picture {sha256:?}"))?;
    let bytes = fs::read(self.pictures_folder(id).join(&named.sha256))
      .map_err(|why| format!("the picture {sha256} of {id} could not be read: {why}"))?;

    Ok(json!({ "type": named.kind, "data": STANDARD.encode(bytes) }))
  }

  // The new bytes among `read` that the record's listing names, written before the record that names them.
  fn keep_pictures(&self, record: &Record, read: &[&Files]) -> Result<(), String> {
    for picture in record.listing.kept_pictures() {
      let Some(file) = read.iter().find_map(|files| files.get(&picture.sha256)) else {
        continue;
      };

      files::write_whole(&self.pictures_folder(&record.id).join(&picture.sha256), &file.bytes)
        .map_err(|why| format!("a picture of {} could not be kept: {why}", record.id))?;
    }

    Ok(())
  }

  // The files of the app's pictures its listing no longer names, removed once the record stands; one that stays is
  // said, since the change is made already.
  fn drop_pictures(&self, record: &Record, said: &mut Vec<String>) {
    let named: BTreeSet<&str> =
      record.listing.kept_pictures().map(|picture| picture.sha256.as_str()).collect();
    let held = match fs::read_dir(self.pictures_folder(&record.id)) {
      Ok(held) => held,
      Err(why) if why.kind() == io::ErrorKind::NotFound => return,
      Err(why) => {
        said.push(format!("the old pictures of {} stay: {why}", record.id));
        return;
      }
    };

    for entry in held.flatten() {
      let unnamed = entry.file_name().to_str().is_none_or(|name| !named.contains(name));

      if unnamed && let Err(why) = fs::remove_file(entry.path()) {
        said.push(format!("an old picture of {} stays: {why}", record.id));
      }
    }
  }

  /// A version's bundle as kept, its hash reckoned again and refused where it is not the one recorded.
  pub fn source(&self, id: &str, version: Option<&str>) -> Result<Value, String> {
    let record = self.must(id)?;
    let shared = record.version(version)?;
    let file = self.source_file(id, &shared.version);
    let bundle: Bundle = fs::read_to_string(&file)
      .map_err(|why| why.to_string())
      .and_then(|text| serde_json::from_str(&text).map_err(|why| why.to_string()))
      .map_err(|why| format!("the source of {id} {} does not read: {why}", shared.version))?;
    let hash = source_hash(&bundle.files);

    if hash != shared.source_hash {
      return Err(format!(
        "the source of {id} {} kept here does not match the hash recorded as it was shared",
        shared.version
      ));
    }

    Ok(json!({ "version": shared.version, "sourceHash": hash, "files": bundle.files }))
  }
}

/// One share as it is asked.
#[derive(Clone, Debug)]
pub struct Share<'a> {
  pub maker: &'a str,
  pub unit: &'a str,
  pub version: &'a str,
  pub targets: Value,
  pub bundle: Bundle,
  pub review_required: bool,
  /// The maker's language, which a plain text the item names no language for is read in.
  pub language: Option<&'a str>,
  /// The name of the repository the bundle came from, which names a plugin that names none itself.
  pub repository_name: Option<&'a str>,
  /// What the publisher sets of the listing with this version.
  pub listing: Option<ListingEdit>,
}

// The app's two settings declared on the chain, named as the record now is.
fn declare_settings(chain: &Chain, record: &Record, key: &str) -> Result<Vec<String>, String> {
  let text = |by_locale: &BTreeMap<String, String>, one: &str| {
    if by_locale.is_empty() { Text::from(one) } else { Text::Locales(by_locale.clone()) }
  };
  let shown = text(&record.titles, &record.title);
  let app = AppPart {
    key: key.to_owned(),
    name: shown.clone(),
    description: if record.descriptions.is_empty() {
      shown
    } else {
      text(&record.descriptions, &record.description)
    },
    language: record.language.clone(),
    icon: None,
    offered: false,
    on: false,
  };

  chain
    .declare(&app)
    .map_err(|why| format!("the settings of the app {key} could not be declared: {why}"))
}

/// A version of a maker's plugin shared into the catalogue: the bundle checked, its two settings declared on the
/// chain, neither offered nor on by default, the bundle kept and the version recorded with its hash. Answers the record as it stands.
pub fn share(
  catalogue: &Catalogue,
  chain: &Chain,
  asked: &Share,
  said: &mut Vec<String>,
) -> Result<Record, String> {
  if !owner_name(asked.maker) || !owner_name(asked.unit) {
    return Err("the maker and the unit are named by letters, digits, `-` and `_`".to_owned());
  }

  if !version_name(asked.version) {
    return Err(format!("{:?} is no version's name", asked.version));
  }

  let scratch = catalogue.root.join(".reading").join(format!("{}-{}", now_ms(), std::process::id()));
  let read = read_plugin(&scratch, &asked.bundle, "app", asked.language, asked.repository_name)?;
  let memories = read_memory_pack(&asked.bundle)?;
  let name = read.name.clone();
  let language = read.language.clone().unwrap_or_else(|| FALLBACK_LANGUAGE.to_owned());

  language_faults(Some(&language))?;

  let id = format!("{}-{name}", asked.maker);
  let key = app_key(&catalogue.company, asked.maker, &name);
  let titles = read.title.by_locale(&language);
  let descriptions = read.description.by_locale(&language);
  let title = read.title.in_locale(&language).unwrap_or_else(|| read.title.one()).to_owned();
  let description = read
    .description
    .in_locale(&language)
    .unwrap_or_else(|| read.description.one())
    .to_owned();

  let _locked = catalogue.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
  let kept = catalogue.get(&id);
  let hash = source_hash(&asked.bundle.files);

  match &kept {
    Some(record) => {
      // A version's name stands for one content; that content is taken again, as after a withdrawal.
      if record
        .versions
        .iter()
        .any(|one| one.version == asked.version && one.source_hash != hash)
      {
        return Err(format!("the app {id} has shared version {} already", asked.version));
      }

      if let Some(why) = record.swap_fault(&read.parts) {
        return Err(why);
      }
    }
    None => {
      if let Some(other) = catalogue.list().into_iter().find(|other| other.key == key) {
        return Err(format!(
          "name-taken: {name:?} would stand under the settings of the app {}; give it another name",
          other.id
        ));
      }
    }
  }

  // The edit's pictures are read before anything is declared or written; a hash it keeps is one that stands or one
  // the version brings.
  let standing = kept.as_ref().map(|record| record.listing.clone()).unwrap_or_default();
  let brought = read.listing.clone().unwrap_or_default();
  let chosen = asked.listing.as_ref().map(|edit| edit.choose(&[&standing, &brought])).transpose()?;
  let now = now_ms();
  let mut record = kept.unwrap_or_else(|| Record {
    id: id.clone(),
    kind: read.kind.to_owned(),
    key: key.clone(),
    name: name.clone(),
    title: title.clone(),
    description: description.clone(),
    language: None,
    titles: BTreeMap::new(),
    descriptions: BTreeMap::new(),
    machine: BTreeSet::new(),
    listing: Listing::default(),
    listed: BTreeSet::new(),
    maker: asked.maker.to_owned(),
    owner: asked.maker.to_owned(),
    unit: asked.unit.to_owned(),
    targets: Value::Array(Vec::new()),
    versions: Vec::new(),
    withdrawn: None,
    installs: BTreeMap::new(),
    promotion: None,
    origin: None,
    registry_origin: None,
    shared_at: now,
    updated_at: now,
  });

  // The parts made up for older versions are written from here on: the record's kind and texts are about to move.
  for version in &mut record.versions {
    version.filled = false;
  }

  let kept_text = listing::holds_text(&record);

  listing::fill(&mut record, titles, descriptions, read.listing);
  record.kind = read.kind.to_owned();

  if !kept_text {
    record.language = Some(language);
    record.title = title;
    record.description = description;
  }

  record.settle_text();

  if let Some((edit, chosen)) = asked.listing.as_ref().zip(chosen.as_ref()) {
    edit.apply(&mut record, chosen);
  }

  said.extend(declare_settings(chain, &record, &key)?);

  // The source is kept as its text alone; the pictures the listing names stand beside it.
  let bundle =
    serde_json::to_string(&json!({ "files": asked.bundle.files })).map_err(|why| why.to_string())?;
  let edited = chosen.map(|chosen| chosen.files).unwrap_or_default();

  files::write_whole(&catalogue.source_file(&id, asked.version), bundle.as_bytes())
    .map_err(|why| format!("the source of {id} could not be kept: {why}"))?;

  record.unit = asked.unit.to_owned();
  record.targets = asked.targets.clone();
  record.withdrawn = None;

  // Shared again, the same content keeps what was said of it and who approved it, and stands newest.
  let earlier = record
    .versions
    .iter()
    .position(|one| one.version == asked.version)
    .map(|at| record.versions.remove(at));
  let (review, approval) = match earlier {
    Some(one) => (one.review, one.approval),
    None => (
      Review {
        state: "pending".to_owned(),
        report: None,
        at: None,
      },
      Approval {
        required: false,
        by: None,
        at: None,
      },
    ),
  };

  record.versions.push(Version {
    version: asked.version.to_owned(),
    source_hash: hash.clone(),
    permissions: read.permissions,
    parts: read.parts,
    left_out: read.left_out,
    filled: false,
    memories,
    extension: read.extension,
    shared_at: now,
    review,
    approval: Approval {
      required: asked.review_required,
      ..approval
    },
  });
  catalogue.keep_pictures(&record, &[&edited, &read.files])?;
  catalogue.put(&mut record)?;
  catalogue.drop_pictures(&record, said);
  said.push(format!("shared {id} version {} as {hash}", asked.version));
  Ok(record)
}

/// A bundle read as a plugin and nothing kept: what a share of it would say it is — its kind, its name, its texts,
/// the language a plain text is written in, what it asks for, the items it holds, what it holds that is not installed,
/// the listing it gives, its memory pack and its extension manifest (docs/catalogue.md, 「A source bundle」). Whoever
/// installs from outside the catalogue shows this before anything is kept, so every refusal of a share is said here
/// first, and nothing is written or declared.
pub fn preview(data_root: &Path, bundle: &Bundle, repository_name: Option<&str>) -> Result<Value, String> {
  let scratch = catalogues(data_root)
    .join(".preview")
    .join(format!("{}-{}", now_ms(), std::process::id()));
  let read = read_plugin(&scratch, bundle, "item", None, repository_name);
  let _ = fs::remove_dir_all(&scratch);
  let Plugin {
    kind,
    name,
    title,
    description,
    language,
    permissions,
    parts,
    left_out,
    listing,
    extension,
    files,
  } = read?;
  let picture_files: BTreeMap<String, String> =
    files.into_iter().map(|(sha256, file)| (sha256, file.from)).collect();

  Ok(json!({
    "kind": kind,
    "name": name,
    "title": title,
    "description": description,
    "language": language,
    "permissions": permissions,
    "parts": parts,
    "leftOut": left_out,
    "listing": listing,
    "pictureFiles": picture_files,
    "memories": read_memory_pack(bundle)?,
    "extension": extension,
  }))
}

/// One locale's texts of a plugin.
#[derive(Clone, Copy, Debug)]
pub struct LocaleText<'a> {
  pub title: &'a str,
  pub description: &'a str,
  /// The long description, left as it is where none is given.
  pub details: Option<&'a str>,
}

/// One locale's text of an item set, `machine` where a translation wrote it, or cleared where `text` is none; the
/// last locale an item holds is never cleared (docs/catalogue.md, 「Text in several languages」).
pub fn set_text(
  catalogue: &Catalogue,
  id: &str,
  locale: &str,
  text: Option<LocaleText>,
  machine: bool,
) -> Result<Record, String> {
  if !LOCALES.contains(&locale) {
    return Err(format!("`{locale}` is no locale: {}", LOCALES.join(", ")));
  }

  catalogue.change(id, |record| {
    match text {
      Some(LocaleText {
        title,
        description,
        details,
      }) => {
        if [Some(title), Some(description), details]
          .into_iter()
          .flatten()
          .any(|one| one.trim().is_empty())
        {
          return Err("a locale's text holds a title and a description, and no empty one".to_owned());
        }

        record.titles.insert(locale.to_owned(), title.to_owned());
        record.descriptions.insert(locale.to_owned(), description.to_owned());

        if let Some(details) = details {
          record.listing.details.insert(locale.to_owned(), details.to_owned());
        }

        if machine {
          record.machine.insert(locale.to_owned());
        } else {
          record.machine.remove(locale);

          // A translation put right holds no later manifest back; only the record's own language is its source.
          if locale == record.language.as_deref().unwrap_or(FALLBACK_LANGUAGE) {
            listing::mark_texts(record, details.is_some());
          }
        }
      }
      None => {
        let held: BTreeSet<&String> = record.titles.keys().chain(record.descriptions.keys()).collect();

        if held.iter().all(|one| one.as_str() == locale) {
          return Err(format!("the app {id} holds no text but its {locale}, which stays"));
        }

        record.titles.remove(locale);
        record.descriptions.remove(locale);
        record.listing.details.remove(locale);
        record.machine.remove(locale);
      }
    }

    record.settle_text();
    Ok(())
  })
}

/// The publisher's words for a plugin's listing set, with no new version.
pub fn set_listing(
  catalogue: &Catalogue,
  id: &str,
  edit: &ListingEdit,
  said: &mut Vec<String>,
) -> Result<Record, String> {
  let _locked = catalogue.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
  let mut record = catalogue.must(id)?;
  let chosen = edit.choose(&[&record.listing])?;

  edit.apply(&mut record, &chosen);
  catalogue.keep_pictures(&record, &[&chosen.files])?;
  catalogue.put(&mut record)?;
  catalogue.drop_pictures(&record, said);
  Ok(record)
}

/// The outside registry the plugin came from, none taking it away.
pub fn set_registry_origin(
  catalogue: &Catalogue,
  id: &str,
  origin: Option<RegistryRow>,
) -> Result<Record, String> {
  catalogue.change(id, |record| {
    record.registry_origin = Some(store::Sourced::own(origin));
    Ok(())
  })
}

/// The app withdrawn: no new install from now; every copy goes on.
pub fn withdraw(catalogue: &Catalogue, id: &str) -> Result<Record, String> {
  catalogue.change(id, |record| {
    record.withdrawn.get_or_insert(now_ms());
    Ok(())
  })
}

/// A version's review written: `written` with its report, or `failed` with why none was.
pub fn review(
  catalogue: &Catalogue,
  id: &str,
  version: &str,
  state: &str,
  report: &str,
) -> Result<Record, String> {
  if !matches!(state, "written" | "failed") {
    return Err(format!("{state:?} is no review's state: written or failed"));
  }

  catalogue.change(id, |record| {
    let shared = record.version_mut(version)?;

    shared.review = Review {
      state: state.to_owned(),
      report: Some(report.to_owned()),
      at: Some(now_ms()),
    };
    Ok(())
  })
}

/// A version approved by a head.
pub fn approve(catalogue: &Catalogue, id: &str, version: &str, by: &str) -> Result<Record, String> {
  catalogue.change(id, |record| {
    let shared = record.version_mut(version)?;

    shared.approval.by = Some(by.to_owned());
    shared.approval.at = Some(now_ms());
    Ok(())
  })
}

/// A receiver's copy kept: the version it stands on and how it came.
pub fn install(
  catalogue: &Catalogue,
  id: &str,
  account: &str,
  version: &str,
  how: &str,
) -> Result<Record, String> {
  if !owner_name(account) {
    return Err(format!("{account:?} is no account's name"));
  }

  if !matches!(how, "self" | "unit") {
    return Err(format!("{how:?} is no way a copy comes: self or unit"));
  }

  catalogue.change(id, |record| {
    record.version(Some(version))?;
    record.installs.insert(
      account.to_owned(),
      Install {
        version: version.to_owned(),
        how: how.to_owned(),
        at: now_ms(),
      },
    );
    Ok(())
  })
}

/// A receiver's copy let go.
pub fn uninstall(catalogue: &Catalogue, id: &str, account: &str) -> Result<Record, String> {
  catalogue.change(id, |record| {
    record.installs.remove(account);
    Ok(())
  })
}

/// Every app `from` owns passed to the account taking them over, either empty for no owner; answers the ids passed.
pub fn pass(catalogue: &Catalogue, from: &str, to: &str) -> Result<Vec<String>, String> {
  if !to.is_empty() && !owner_name(to) {
    return Err(format!("{to:?} is no account's name"));
  }

  let _locked = catalogue.lock().map_err(|why| format!("the catalogue could not be locked: {why}"))?;
  let mut passed = Vec::new();

  for mut record in catalogue.list() {
    if record.owner == from {
      record.owner = to.to_owned();
      catalogue.put(&mut record)?;
      passed.push(record.id);
    }
  }

  Ok(passed)
}

/// The request to make an app a platform app kept, the latest standing.
pub fn promote(catalogue: &Catalogue, id: &str, by: &str, note: &str) -> Result<Record, String> {
  catalogue.change(id, |record| {
    record.promotion = Some(Promotion {
      by: by.to_owned(),
      at: now_ms(),
      note: note.to_owned(),
    });
    Ok(())
  })
}

// Every company's catalogue standing under the data root, in order of the companies' names.
pub(crate) fn every_catalogue(data_root: &Path) -> Vec<Catalogue> {
  let mut companies: Vec<String> = fs::read_dir(catalogues(data_root))
    .into_iter()
    .flatten()
    .flatten()
    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
    .filter_map(|entry| entry.file_name().into_string().ok())
    .filter(|name| owner_name(name))
    .collect();

  companies.sort();
  companies.iter().filter_map(|company| Catalogue::of(data_root, company).ok()).collect()
}

/// Every company's requests to make an app a platform app, newest first.
pub fn promotions(data_root: &Path) -> Vec<Value> {
  let mut found: Vec<Value> = every_catalogue(data_root)
    .into_iter()
    .flat_map(|catalogue| {
      catalogue
        .list()
        .into_iter()
        .filter_map(|record| {
          let promotion = record.promotion?;

          Some(json!({
            "company": catalogue.company,
            "id": record.id,
            "title": record.title,
            "maker": record.maker,
            "by": promotion.by,
            "at": promotion.at,
            "note": promotion.note,
          }))
        })
        .collect::<Vec<_>>()
    })
    .collect();

  found.sort_by_key(|one| std::cmp::Reverse(one["at"].as_u64().unwrap_or(0)));
  found
}
