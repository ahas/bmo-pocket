//! What a source bundle holds, read and checked as the kind the file at its root names (docs/catalogue.md, 「A
//! source bundle」 and 「Kinds」).

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use bmo_tool::manifest::{LOCALES, MANIFEST, Manifest, PermissionsPart, Text};
use serde::{Deserialize, Serialize};

use super::{
  BUNDLE_MOST, Bundle, KIND_FILES, MCP, MEMORY_PACK, MEMORY_PACK_KIND, PERSONA, PROMPT, Permissions, SKILL,
  app_name, inside, skill_name,
};
use crate::extension::{Declared, EXTENSION};
use crate::placed::schema_faults;

// The bounds a memory pack keeps.
const PACK_MOST: usize = 20;
const PACK_KEY_MOST: usize = 48;
const PACK_TEXT_MOST: usize = 600;
const PACK_CONDITION_MOST: usize = 200;

/// One lesson of a memory pack, as the version keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackedMemory {
  pub key: String,
  #[serde(rename = "type")]
  pub kind: String,
  pub text: String,
  pub recall_condition: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub importance: Option<u8>,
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
  recall_condition: String,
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
    let condition = row.recall_condition.trim();

    if text.is_empty() || text.chars().count() > PACK_TEXT_MOST {
      return Err(format!("the lesson {:?} holds 1 to {PACK_TEXT_MOST} characters of text", row.key));
    }

    if condition.is_empty() || condition.chars().count() > PACK_CONDITION_MOST {
      return Err(format!(
        "the lesson {:?} holds a recall condition of 1 to {PACK_CONDITION_MOST} characters",
        row.key
      ));
    }

    if row.importance.is_some_and(|importance| !(1..=10).contains(&importance)) {
      return Err(format!("the lesson {:?} has an importance of 1 to 10", row.key));
    }

    kept.push(PackedMemory {
      key: row.key,
      kind: row.kind,
      text: text.to_owned(),
      recall_condition: condition.to_owned(),
      importance: row.importance,
    });
  }

  Ok(kept)
}

/// What a bundle reads as, whatever its kind: its name, its texts and the language a plain one is written in, and
/// what it asks for.
#[derive(Clone, Debug)]
pub struct Read {
  pub kind: &'static str,
  pub name: String,
  pub title: Text,
  pub description: Text,
  pub language: Option<String>,
  pub permissions: Permissions,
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
    .map(|front| front.description.trim().to_owned())
    .filter(|one| !one.is_empty())
}

// A markdown item — a skill, a persona or a system prompt — read off its bundle: its name and one-line description
// in its front matter, its texts where it gives them, and its body as its program reads it.
fn read_document(bundle: &Bundle, file: &str, kind: &'static str) -> Result<Read, String> {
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
  })
}

/// A bundle read as the kind the file at its root names (docs/catalogue.md, 「Kinds」); a bundle of `MEMORY_PACK`
/// alone is a memory pack's own kind, named by `declared`; refused where no kind file stands, or more than one.
pub fn read_bundle(scratch: &Path, bundle: &Bundle, declared: Option<&Declared>) -> Result<Read, String> {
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
    [] if bundle.files.contains_key(MEMORY_PACK) => read_pack(bundle, declared),
    [] => Err(format!(
      "the bundle holds none of {MANIFEST}, {SKILL}, {MCP}, {PERSONA}, {PROMPT} and {MEMORY_PACK} at its root"
    )),
    _ => Err(format!(
      "the bundle holds more than one kind file at its root: it holds {MANIFEST}, {SKILL}, {MCP}, {PERSONA} and \
       {PROMPT}, one of which names its kind"
    )),
  }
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

// What a share and a preview both read first: the bundle's paths and size held, then the item read as its kind,
// through `scratch`; `whose` names the folder a path climbs out of.
pub(super) fn read_checked(scratch: &Path, bundle: &Bundle, whose: &str) -> Result<Read, String> {
  if let Some(path) = bundle.files.keys().find(|path| !inside(path)) {
    return Err(format!("the bundle holds a file {path:?} outside the {whose}'s folder"));
  }

  if bundle.files.values().map(String::len).sum::<usize>() > BUNDLE_MOST {
    return Err(format!("the bundle holds more than {BUNDLE_MOST} bytes"));
  }

  let declared = crate::extension::declared(bundle)?;

  read_bundle(scratch, bundle, declared.as_ref())
}
