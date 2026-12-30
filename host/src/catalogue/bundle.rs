//! What a source bundle holds, read and checked as a plugin of one item or several (docs/catalogue.md, 「A source
//! bundle」 and 「Kinds」).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::{fs, io};

use bmo_tool::manifest::{LOCALES, MANIFEST, Manifest, PermissionsPart, Text};
use serde::{Deserialize, Serialize};

use super::listing::Listing;
use super::picture::{Files, Gathered};
use super::voice::{PartVoice, VoiceFile};
use super::{
  BUNDLE_MOST, Bundle, FALLBACK_LANGUAGE, KIND_FILES, MCP, MEMORY_PACK, MEMORY_PACK_KIND, PERSONA, PROMPT,
  Permissions, SKILL, VOICE, app_name, foreign, inside, skill_name,
};
use crate::extension::{Declared, EXTENSION, Extension, Foldered};
use crate::placed::schema_faults;

// The bounds a memory pack keeps.
const PACK_MOST: usize = 20;
const PACK_KEY_MOST: usize = 48;
const PACK_TEXT_MOST: usize = 600;
const PACK_WORDS_MOST: usize = 200;

/// The most items one plugin holds.
const PARTS_MOST: usize = 50;

/// One item a version holds (docs/catalogue.md, 「A version」).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
  pub kind: String,
  pub name: String,
  /// The folder of the bundle it stands in, empty where it is the whole bundle.
  pub path: String,
  pub titles: BTreeMap<String, String>,
  pub descriptions: BTreeMap<String, String>,
  pub permissions: Permissions,
  /// An app's entries.
  #[serde(default)]
  pub tools: Vec<PartTool>,
  /// The events a skill's front matter runs commands on while it is in use.
  #[serde(default)]
  pub hooks: Vec<String>,
  /// What a voice is: the language it speaks, where it comes from, its terms and its files.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub voice: Option<PartVoice>,
}

/// One tool a part serves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartTool {
  pub name: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub title: Option<String>,
  pub description: String,
}

/// Something a bundle holds that there is no place for here, so it is neither installed nor run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
  pub kind: String,
  pub name: String,
  pub path: String,
}

/// One lesson of a memory pack, as the version keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "KeptLesson")]
pub struct PackedMemory {
  pub key: String,
  #[serde(rename = "type")]
  pub kind: String,
  pub text: String,
  /// The situations that call for it, each in a node's words.
  pub situations: Vec<String>,
  /// The matters that call for it, each in a node's words.
  pub matters: Vec<String>,
  /// Whether it stands before every turn.
  pub always: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub importance: Option<u8>,
}

// A lesson as a version keeps it; one kept with a recall condition alone says it as a situation and stands
// before every turn, as it did.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeptLesson {
  key: String,
  #[serde(rename = "type")]
  kind: String,
  text: String,
  #[serde(default)]
  situations: Vec<String>,
  #[serde(default)]
  matters: Vec<String>,
  #[serde(default)]
  always: bool,
  #[serde(default)]
  recall_condition: Option<String>,
  #[serde(default)]
  importance: Option<u8>,
}

impl From<KeptLesson> for PackedMemory {
  fn from(kept: KeptLesson) -> Self {
    let mut lesson = Self {
      key: kept.key,
      kind: kept.kind,
      text: kept.text,
      situations: kept.situations,
      matters: kept.matters,
      always: kept.always,
      importance: kept.importance,
    };
    if let Some(condition) = kept.recall_condition {
      lesson.situations.push(condition);
      lesson.always = true;
    }
    lesson
  }
}

// The pack as its file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackFile {
  #[serde(default)]
  memory: Vec<PackRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackRow {
  key: String,
  #[serde(rename = "type")]
  kind: String,
  text: String,
  #[serde(default)]
  situations: Vec<String>,
  #[serde(default)]
  matters: Vec<String>,
  #[serde(default)]
  always: bool,
  recall_condition: Option<String>,
  importance: Option<u8>,
}

/// The bundle's memory pack read and checked, none where it carries none (docs/catalogue.md, 「Kinds」).
pub fn read_memory_pack(bundle: &Bundle) -> Result<Vec<PackedMemory>, String> {
  let Some(text) = bundle.files.get(MEMORY_PACK) else {
    return Ok(vec![]);
  };
  let file: PackFile =
    toml::from_str(text).map_err(|why| format!("its {MEMORY_PACK} does not read: {why}"))?;

  if file.memory.is_empty() || file.memory.len() > PACK_MOST {
    return Err(format!(
      "its {MEMORY_PACK} holds {} lessons; it holds 1 to {PACK_MOST}",
      file.memory.len()
    ));
  }

  let mut seen = BTreeSet::new();
  let mut kept = Vec::new();

  for row in file.memory {
    let key_reads = row.key.len() <= PACK_KEY_MOST
      && row
        .key
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
      && row
        .key
        .chars()
        .all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-');

    if !key_reads {
      return Err(format!("its {MEMORY_PACK} names a lesson {:?}, which is no key", row.key));
    }

    if !seen.insert(row.key.clone()) {
      return Err(format!("its {MEMORY_PACK} names the lesson {:?} twice", row.key));
    }

    if row.kind != "tip" && row.kind != "check" {
      return Err(format!(
        "its {MEMORY_PACK} gives the lesson {:?} the type {:?}; it is tip or check",
        row.key, row.kind
      ));
    }

    let text = row.text.trim();

    if text.is_empty() || text.chars().count() > PACK_TEXT_MOST {
      return Err(format!("the lesson {:?} holds 1 to {PACK_TEXT_MOST} characters of text", row.key));
    }

    if row.importance.is_some_and(|importance| !(1..=10).contains(&importance)) {
      return Err(format!("the lesson {:?} has an importance of 1 to 10", row.key));
    }

    let lesson = PackedMemory::from(KeptLesson {
      key: row.key,
      kind: row.kind,
      text: text.to_owned(),
      situations: row.situations.iter().map(|words| words.trim().to_owned()).collect(),
      matters: row.matters.iter().map(|words| words.trim().to_owned()).collect(),
      always: row.always,
      recall_condition: row.recall_condition.map(|words| words.trim().to_owned()),
      importance: row.importance,
    });
    let mut words = lesson.situations.iter().chain(&lesson.matters);

    if (!lesson.always && words.clone().next().is_none())
      || words.any(|words| words.is_empty() || words.chars().count() > PACK_WORDS_MOST)
    {
      return Err(format!(
        "the lesson {:?} says when it is needed by `situations`, `matters`, each of 1 to {PACK_WORDS_MOST} \
         characters, or `always`",
        lesson.key
      ));
    }

    kept.push(lesson);
  }

  Ok(kept)
}

/// What one item reads as, whatever its kind: its name, its texts and the language a plain one is written in, what it
/// asks for, the tools it serves, the events it runs commands on and, for a voice, what is shown of it.
#[derive(Clone, Debug)]
pub(super) struct Read {
  pub kind: &'static str,
  pub name: String,
  pub title: Text,
  pub description: Text,
  pub language: Option<String>,
  pub permissions: Permissions,
  pub tools: Vec<PartTool>,
  pub hooks: Vec<String>,
  pub voice: Option<PartVoice>,
}

/// What a bundle reads as: the plugin's name, its texts and the items it holds.
#[derive(Clone, Debug)]
pub(super) struct Plugin {
  /// The kind of the one item it holds, `plugin` where it holds several.
  pub kind: &'static str,
  pub name: String,
  pub title: Text,
  pub description: Text,
  pub language: Option<String>,
  pub permissions: Permissions,
  pub parts: Vec<Part>,
  pub left_out: Vec<LeftOut>,
  pub listing: Option<Listing>,
  pub extension: Option<Extension>,
  /// The bytes of the pictures its listing names.
  pub files: Files,
}

// A skill's front matter: what a share reads of it. Every other key stays the program's.
#[derive(Deserialize)]
struct FrontMatter {
  name: String,
  description: String,
  #[serde(default)]
  title: Option<Text>,
  #[serde(default)]
  summary: Option<Text>,
  #[serde(default)]
  language: Option<String>,
  #[serde(default)]
  hooks: Option<serde_norway::Value>,
}

// The events a front matter's `hooks` names; a value of another shape is still said to run something.
fn hook_events(hooks: Option<serde_norway::Value>) -> Vec<String> {
  match hooks {
    None | Some(serde_norway::Value::Null) => Vec::new(),
    Some(serde_norway::Value::Mapping(events)) => {
      events.keys().filter_map(|event| event.as_str().map(str::to_owned)).collect()
    }
    Some(_) => vec!["hooks".to_owned()],
  }
}

/// An MCP server's declaration, `mcp.toml` (docs/catalogue.md, 「Kinds」).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpFile {
  pub server: ServerPart,
  #[serde(default)]
  pub permissions: PermissionsPart,
}

/// The `[server]` table of an MCP server's declaration.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerPart {
  pub name: String,
  pub title: Text,
  pub description: Text,
  #[serde(default)]
  pub language: Option<String>,
  pub transport: String,
  #[serde(default)]
  pub command: Vec<String>,
  #[serde(default)]
  pub build: Option<String>,
  #[serde(default)]
  pub url: Option<String>,
  #[serde(default)]
  pub auth: Option<String>,
  #[serde(default)]
  pub header: Option<String>,
  #[serde(default)]
  pub secret: Option<String>,
}

impl McpFile {
  /// The declaration a text holds, held to its rules: a local server names a command, a remote one an `http` or
  /// `https` address and, where it authenticates, the secret's name and, for a header, the header's.
  pub fn read(text: &str) -> Result<Self, String> {
    let file: Self = toml::from_str(text).map_err(|why| format!("its {MCP} does not read: {why}"))?;
    let server = &file.server;

    if !app_name(&server.name) {
      return Err(format!("{:?} is no MCP server's name", server.name));
    }

    if server.title.is_empty() || server.description.is_empty() {
      return Err(format!("the MCP server {} has no title or no description", server.name));
    }

    for text in [&server.title, &server.description] {
      text.faults()?;
    }

    language_faults(server.language.as_deref())?;

    match server.transport.as_str() {
      "local" => {
        if server.command.first().is_none_or(|word| word.trim().is_empty()) {
          return Err("a local MCP server names its command".to_owned());
        }

        if server.url.is_some()
          || server.auth.is_some()
          || server.header.is_some()
          || server.secret.is_some()
        {
          return Err("a local MCP server names no address, auth, header or secret".to_owned());
        }
      }
      "remote" => {
        let url = server.url.as_deref().unwrap_or_default();
        let parsed = url::Url::parse(url).map_err(|why| format!("{url:?} is no address: {why}"))?;

        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
          return Err(format!("{url:?} is no http or https address"));
        }

        if !server.command.is_empty() || server.build.is_some() {
          return Err("a remote MCP server names no command and no build".to_owned());
        }

        match (server.auth.as_deref().unwrap_or("none"), &server.secret, &server.header) {
          ("none", None, None) => {}
          ("bearer", Some(secret), None) | ("header", Some(secret), Some(_))
            if bmo_tool::manifest::secret_name(secret) => {}
          (auth, _, _) => {
            return Err(format!(
              "auth {auth:?}: none names no secret; bearer names its secret; header names its header and its secret"
            ));
          }
        }
      }
      other => return Err(format!("{other:?} is no transport: local or remote")),
    }

    file.permissions.faults()?;
    Ok(file)
  }

  /// What its calls ask for: its `[permissions]`, and a remote server's host and secret beside them.
  pub fn permissions(&self) -> Permissions {
    let mut network = self.permissions.network.clone();
    let mut secrets = self.permissions.secrets.clone();

    if let Some(url) = self.server.url.as_deref().and_then(|url| url::Url::parse(url).ok())
      && let Some(host) = url.host_str()
    {
      let address = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
      };

      if !network.contains(&address) {
        network.push(address);
      }
    }

    if let Some(secret) = &self.server.secret
      && !secrets.contains(secret)
    {
      secrets.push(secret.clone());
    }

    Permissions { network, secrets }
  }
}

pub(super) fn language_faults(language: Option<&str>) -> Result<(), String> {
  match language {
    Some(language) if !LOCALES.contains(&language) => {
      Err(format!("`{language}` is no locale: {}", LOCALES.join(", ")))
    }
    _ => Ok(()),
  }
}

// An item's front matter and body: the markdown convention of a YAML mapping between a first line of `---` and the
// next, which the `SKILL`, `PERSONA` and `PROMPT` files all hold. The mapping is read by the YAML library; only its
// two fences are found here, since no library of the workspace reads a markdown file's front matter.
fn front_matter(file: &str, text: &str) -> Result<FrontMatter, String> {
  let mut lines = text.split_inclusive('\n');
  let opening = lines.next().unwrap_or_default();

  if opening.trim_end() != "---" {
    return Err(format!("its {file} opens on no front matter"));
  }

  let mut yaml = String::new();

  for line in lines {
    if line.trim_end() == "---" {
      let read: FrontMatter = serde_norway::from_str(&yaml)
        .map_err(|why| format!("its {file}'s front matter does not read: {why}"))?;

      return Ok(read);
    }

    yaml.push_str(line);
  }

  Err(format!("its {file}'s front matter is never closed"))
}

/// The one-line description a markdown item's front matter gives, none where its front matter does not read.
pub(crate) fn front_matter_description(text: &str) -> Option<String> {
  front_matter(SKILL, text)
    .ok()
    .map(|front| front.description)
    .or_else(|| plain_description(text))
    .map(|one| one.trim().to_owned())
    .filter(|one| !one.is_empty())
}

// A plain one-line `description` holding `: ` is no YAML, and no maintained library reads it, yet the programs
// that run a skill do. It is read off its line for the telling alone; a share still reads strictly.
fn plain_description(text: &str) -> Option<String> {
  let mut lines = text.lines();

  if lines.next()?.trim_end() != "---" {
    return None;
  }

  let mut front = lines.take_while(|line| line.trim_end() != "---");
  let value = front.find_map(|line| line.strip_prefix("description: "))?.trim();
  let continued = front.next().is_some_and(|line| line.starts_with([' ', '\t']));
  let plain = !value.starts_with(['"', '\'', '|', '>', '[', '{', '&', '*', '!']);

  (plain && !continued).then(|| value.to_owned())
}

// A markdown item — a skill, a persona or a system prompt — read off its bundle: its name and one-line description
// in its front matter, its texts where it gives them, and its body as its program reads it.
pub(super) fn read_document(bundle: &Bundle, file: &str, kind: &'static str) -> Result<Read, String> {
  let text = bundle.files.get(file).ok_or_else(|| format!("the bundle holds no {file}"))?;
  let front = front_matter(file, text)?;

  if !skill_name(&front.name) {
    return Err(format!("{:?} is no {kind}'s name", front.name));
  }

  if front.description.trim().is_empty() {
    return Err(format!("the {kind} {} has no description", front.name));
  }

  for text in front.title.iter().chain(front.summary.iter()) {
    text.faults()?;
  }

  language_faults(front.language.as_deref())?;

  Ok(Read {
    kind,
    title: front.title.unwrap_or_else(|| front.name.clone().into()),
    description: front.summary.unwrap_or_else(|| front.description.clone().into()),
    name: front.name,
    language: front.language,
    permissions: Permissions::default(),
    tools: Vec::new(),
    hooks: hook_events(front.hooks),
    voice: None,
  })
}

// A memory pack standing alone read off its bundle: the pack's lessons are the item, so the item is named and
// described by its extension manifest alone, and an empty pack is no item.
fn read_pack(bundle: &Bundle, declared: Option<&Declared>) -> Result<Read, String> {
  let said = format!(
    "a bundle of {MEMORY_PACK} alone is a {MEMORY_PACK_KIND} item, which its {EXTENSION} names and describes"
  );
  let declared = declared.ok_or_else(|| said.clone())?;
  let name = declared.name.clone();
  let description =
    declared.description.clone().filter(|one| !one.is_empty()).ok_or_else(|| said.clone())?;

  if !skill_name(&name) {
    return Err(format!("{name:?} is no {MEMORY_PACK_KIND}'s name"));
  }

  if read_memory_pack(bundle)?.is_empty() {
    return Err(format!("the {MEMORY_PACK_KIND} {name} leaves no lesson"));
  }

  Ok(Read {
    kind: MEMORY_PACK_KIND,
    title: declared.display_name.clone().unwrap_or_else(|| name.clone().into()),
    description,
    name,
    language: None,
    permissions: Permissions::default(),
    tools: Vec::new(),
    hooks: Vec::new(),
    voice: None,
  })
}

// An MCP server read off its bundle.
fn read_mcp(bundle: &Bundle) -> Result<Read, String> {
  let text = bundle.files.get(MCP).ok_or_else(|| format!("the bundle holds no {MCP}"))?;
  let file = McpFile::read(text)?;
  let permissions = file.permissions();
  let server = file.server;

  Ok(Read {
    kind: "mcp",
    name: server.name,
    title: server.title,
    description: server.description,
    language: server.language,
    permissions,
    tools: Vec::new(),
    hooks: Vec::new(),
    voice: None,
  })
}

// A voice read off its bundle.
fn read_voice(bundle: &Bundle) -> Result<Read, String> {
  let text = bundle.files.get(VOICE).ok_or_else(|| format!("the bundle holds no {VOICE}"))?;
  let file = VoiceFile::read(text)?;

  Ok(Read {
    kind: "voice",
    name: file.voice.name.clone(),
    title: file.voice.title.clone(),
    description: file.voice.description.clone(),
    language: file.voice.language.clone(),
    permissions: Permissions::default(),
    tools: Vec::new(),
    hooks: Vec::new(),
    voice: Some(file.shown()),
  })
}

// An app read off its bundle, its manifest read as a personal tool's in a scratch folder.
fn read_app(scratch: &Path, bundle: &Bundle) -> Result<Read, String> {
  let manifest = read_manifest(scratch, bundle)?;
  let name = manifest.tool.name.clone();

  if !app_name(&name) {
    return Err(format!("{name:?} is no app's name"));
  }

  if let Some(why) = schema_faults(&manifest).or_else(|| manifest.personal_faults().err()) {
    return Err(format!("{name}: {why}"));
  }

  let tools = manifest
    .entries
    .iter()
    .map(|entry| PartTool {
      name: entry.name.clone(),
      title: entry.title.clone(),
      description: entry.description.clone(),
    })
    .collect();
  let first = manifest.entries.first();
  let (title, description, language) = match &manifest.app {
    Some(app) => (app.name.clone(), app.description.clone(), app.language.clone()),
    None => (
      first.and_then(|entry| entry.title.clone()).unwrap_or_else(|| name.clone()).into(),
      first.map(|entry| entry.description.clone()).unwrap_or_default().into(),
      None,
    ),
  };

  Ok(Read {
    kind: "app",
    name,
    title,
    description,
    language,
    permissions: Permissions {
      network: manifest.permissions.network.clone(),
      secrets: manifest.permissions.secrets.clone(),
    },
    tools,
    hooks: Vec::new(),
    voice: None,
  })
}

// The one item at a bundle's root, read as the kind the file there names (docs/catalogue.md, 「Kinds」); a bundle of
// `MEMORY_PACK` alone is a memory pack's own kind, named by `declared`; refused where no kind file stands, or more
// than one.
fn read_item(scratch: &Path, bundle: &Bundle, declared: Option<&Declared>) -> Result<Read, String> {
  let named: Vec<&str> = KIND_FILES
    .iter()
    .filter(|(_, file)| bundle.files.contains_key(*file))
    .map(|(kind, _)| *kind)
    .collect();

  match named.as_slice() {
    ["app"] => read_app(scratch, bundle),
    ["skill"] => read_document(bundle, SKILL, "skill"),
    ["mcp"] => read_mcp(bundle),
    ["persona"] => read_document(bundle, PERSONA, "persona"),
    ["system-prompt"] => read_document(bundle, PROMPT, "system-prompt"),
    ["voice"] => read_voice(bundle),
    [] if bundle.files.contains_key(MEMORY_PACK) => read_pack(bundle, declared),
    [] => Err(format!(
      "the bundle holds none of {MANIFEST}, {SKILL}, {MCP}, {PERSONA}, {PROMPT}, {VOICE} and {MEMORY_PACK} at its \
       root"
    )),
    _ => Err(format!(
      "the bundle holds more than one kind file at its root: it holds {MANIFEST}, {SKILL}, {MCP}, {PERSONA}, \
       {PROMPT} and {VOICE}, one of which names its kind"
    )),
  }
}

// The files of one folder of a bundle, by their paths inside it.
fn folder_of(bundle: &Bundle, folder: &str) -> Bundle {
  Bundle {
    files: bundle
      .files
      .iter()
      .filter_map(|(path, text)| Some((path.strip_prefix(folder)?.strip_prefix('/')?, text)))
      .map(|(path, text)| (path.to_owned(), text.clone()))
      .collect(),
    pictures: None,
  }
}

/// The item standing in `folder` of the bundle, read as `kind`.
pub(super) fn read_foldered(
  scratch: &Path,
  bundle: &Bundle,
  kind: &str,
  folder: &str,
) -> Result<Read, String> {
  let inner = folder_of(bundle, folder);
  let read = match kind {
    "app" => read_app(scratch, &inner),
    "skill" => read_document(&inner, SKILL, "skill"),
    "mcp" => read_mcp(&inner),
    "persona" => read_document(&inner, PERSONA, "persona"),
    "system-prompt" => read_document(&inner, PROMPT, "system-prompt"),
    "voice" => read_voice(&inner),
    other => Err(format!("{other:?} stands in no folder")),
  };

  read.map_err(|why| format!("{folder}: {why}"))
}

// Whether two items of a plugin would be placed under one name: apps and MCP servers share a folder on the PC.
fn placed_together(kind: &str) -> &str {
  if matches!(kind, "app" | "mcp") { "app or mcp" } else { kind }
}

/// The plugin named `name` holding the items given, each with the folder it stands in; `language` is the asker's, which
/// a plain text its item names no language for is read in.
pub(super) fn plugin_of(
  name: String,
  title: Text,
  description: Text,
  items: Vec<(String, Read)>,
  language: Option<&str>,
) -> Result<Plugin, String> {
  if items.len() > PARTS_MOST {
    return Err(format!("the bundle holds {} items; a plugin holds at most {PARTS_MOST}", items.len()));
  }

  let mut placed = BTreeSet::new();
  let mut permissions = Permissions::default();
  let kind = match items.as_slice() {
    [(_, only)] => only.kind,
    _ => "plugin",
  };
  let own_language = match items.as_slice() {
    [(_, only)] => only.language.clone(),
    _ => None,
  };
  let mut parts = Vec::new();

  for (path, read) in items {
    if !placed.insert((placed_together(read.kind).to_owned(), read.name.clone())) {
      return Err(format!(
        "the bundle holds two items named {:?} that would be placed under one name",
        read.name
      ));
    }

    for (held, asked) in [
      (&mut permissions.network, &read.permissions.network),
      (&mut permissions.secrets, &read.permissions.secrets),
    ] {
      for one in asked {
        if !held.contains(one) {
          held.push(one.clone());
        }
      }
    }

    let written = read.language.as_deref().or(language).unwrap_or(FALLBACK_LANGUAGE);

    parts.push(Part {
      kind: read.kind.to_owned(),
      titles: read.title.by_locale(written),
      descriptions: read.description.by_locale(written),
      name: read.name,
      path,
      permissions: read.permissions,
      tools: read.tools,
      hooks: read.hooks,
      voice: read.voice,
    });
  }

  Ok(Plugin {
    kind,
    name,
    title,
    description,
    language: own_language.or_else(|| language.map(str::to_owned)),
    permissions,
    parts,
    left_out: Vec::new(),
    listing: None,
    extension: None,
    files: Files::new(),
  })
}

// The plugin of the one item at the bundle's root, which the manifest's texts describe where it gives them.
fn read_single(
  scratch: &Path,
  bundle: &Bundle,
  declared: Option<&Declared>,
  language: Option<&str>,
) -> Result<Plugin, String> {
  let mut read = read_item(scratch, bundle, declared)?;
  let extension = crate::extension::read(bundle, read.kind, &read.name)?;

  if let Some(declared) = declared {
    read.title = declared.display_name.clone().unwrap_or(read.title);
    read.description = declared.description.clone().unwrap_or(read.description);
  }

  let mut plugin = plugin_of(
    read.name.clone(),
    read.title.clone(),
    read.description.clone(),
    vec![(String::new(), read)],
    language,
  )?;

  describe(&mut plugin, extension);
  Ok(plugin)
}

// The manifest kept with the version, and the listing and pictures it gives.
fn describe(plugin: &mut Plugin, read: Option<(Extension, Gathered)>) {
  let Some((extension, gathered)) = read else {
    return;
  };
  let language = plugin.language.as_deref().unwrap_or(FALLBACK_LANGUAGE);

  plugin.listing = extension.listing(language, &gathered);
  plugin.extension = Some(extension);
  plugin.files = gathered.files;
}

// The plugin of the items the manifest files in folders, named and described by the manifest; one item alone lends it
// the texts the manifest leaves out.
fn read_folders(
  scratch: &Path,
  bundle: &Bundle,
  declared: &Declared,
  folders: &[Foldered],
  language: Option<&str>,
) -> Result<Plugin, String> {
  let name = &declared.name;

  if !plugin_name(name) {
    return Err(format!("{name:?} is no plugin's name"));
  }

  let extension = crate::extension::read(bundle, "plugin", name)?;
  let mut items = Vec::new();

  for one in folders {
    let read = read_foldered(scratch, bundle, one.kind, one.folder)?;

    if read.name != one.name {
      return Err(format!("{} holds an item named {:?}; the folder takes its name", one.folder, read.name));
    }

    items.push((one.folder.to_owned(), read));
  }

  let only = match items.as_slice() {
    [(_, only)] => Some(only),
    _ => None,
  };
  let title = declared
    .display_name
    .clone()
    .or_else(|| only.map(|one| one.title.clone()))
    .unwrap_or_else(|| name.clone().into());
  let description = declared
    .description
    .clone()
    .or_else(|| only.map(|one| one.description.clone()))
    .unwrap_or_default();
  let mut plugin = plugin_of(name.clone(), title, description, items, language)?;

  describe(&mut plugin, extension);
  Ok(plugin)
}

/// A plugin's name: a lower-case letter, then lower-case letters, digits, `_` and `-`, at most 64.
pub(super) fn plugin_name(name: &str) -> bool {
  name.len() <= 64
    && name.chars().next().is_some_and(|first| first.is_ascii_lowercase())
    && name
      .chars()
      .all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || matches!(one, '_' | '-'))
}

// The bundle's files written into a scratch folder, its manifest read there as a personal tool's, and the folder
// taken away again.
fn read_manifest(scratch: &Path, bundle: &Bundle) -> Result<Manifest, String> {
  let _ = fs::remove_dir_all(scratch);

  let written = (|| {
    for (path, text) in &bundle.files {
      let to = scratch.join(path);

      if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
      }

      fs::write(to, text)?;
    }

    io::Result::Ok(())
  })();
  let read = written.map_err(|why| format!("the bundle could not be read: {why}")).and_then(|()| {
    let text = fs::read_to_string(scratch.join(MANIFEST))
      .map_err(|why| format!("the bundle holds no {MANIFEST}: {why}"))?;
    let named: toml::Table = text.parse().map_err(|why| format!("its {MANIFEST} does not read: {why}"))?;
    let name = named
      .get("tool")
      .and_then(|tool| tool.get("name"))
      .and_then(toml::Value::as_str)
      .ok_or_else(|| format!("its {MANIFEST} names no tool"))?
      .to_owned();

    Manifest::read(scratch, &name).map_err(|why| format!("its manifest does not read: {why}"))
  });

  let _ = fs::remove_dir_all(scratch);
  read
}

// What a share and a preview both read: the bundle's paths and size held, then the plugin it holds, through
// `scratch`; `whose` names the folder a path climbs out of, and `repository_name` names a repository written for
// another tool that names no plugin itself.
pub(super) fn read_plugin(
  scratch: &Path,
  bundle: &Bundle,
  whose: &str,
  language: Option<&str>,
  repository_name: Option<&str>,
) -> Result<Plugin, String> {
  if let Some(path) = bundle.files.keys().find(|path| !inside(path)) {
    return Err(format!("the bundle holds a file {path:?} outside the {whose}'s folder"));
  }

  let pictures = bundle.pictures.iter().flatten();

  if let Some((path, _)) = pictures.clone().find(|(path, _)| !inside(path)) {
    return Err(format!("the bundle holds a picture {path:?} outside the {whose}'s folder"));
  }

  let texts = bundle.files.values().map(String::len).sum::<usize>();

  // Base64 writes three bytes as four characters, the last of them padded with `=`.
  if texts + pictures.map(|(_, data)| data.trim_end_matches('=').len() * 3 / 4).sum::<usize>() > BUNDLE_MOST
  {
    return Err(format!("the bundle holds more than {BUNDLE_MOST} bytes"));
  }

  let declared = crate::extension::declared(bundle)?;
  let folders = declared.as_ref().map(|one| one.contributes.folders()).unwrap_or_default();
  let at_root = KIND_FILES.iter().any(|(_, file)| bundle.files.contains_key(*file));
  let lone_pack = bundle.files.contains_key(MEMORY_PACK) && !foreign::holds_skills(bundle);
  let mut plugin = match &declared {
    Some(declared) if !folders.is_empty() => read_folders(scratch, bundle, declared, &folders, language)?,
    None if !at_root && !lone_pack => foreign::read(scratch, bundle, language, repository_name)?,
    _ => read_single(scratch, bundle, declared.as_ref(), language)?,
  };

  if declared.is_some() {
    plugin.left_out = foreign::left_out(bundle);
  }

  Ok(plugin)
}
