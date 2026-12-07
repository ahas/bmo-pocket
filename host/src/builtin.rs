//! The store's built-in extensions (docs/catalogue.md, 「Built-in extensions」): a platform service described as an
//! extension by the `bmo-extension.toml` in its own repository, declared by that service's deployment and kept as one
//! record beside the companies' catalogues, where no company's folder holds it. A built-in is installed by nothing:
//! it stands where its service stands, and what a person or a head decides of it is the app's two settings on the
//! delegation chain, which declaring it makes sure stand.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use bmo_tool::manifest::{AppPart, MANIFEST, Manifest, Text, tool_folders};
use serde::{Deserialize, Serialize};

use crate::catalogue::{PackedMemory, SKILL, front_matter_description};
use crate::chain::Chain;
use crate::extension::{CATEGORIES, dependency_name, publisher_name};
use crate::records::now_ms;

/// The folder under the host's own the built-in records stand in, beside `catalogue/`.
const BUILT_IN: &str = "built-in";

// What a built-in may say of itself.
const NAME_MOST: usize = 64;
const CONTRIBUTED_MOST: usize = 64;
const CONTRIBUTIONS_MOST: usize = 200;
const CONTRIBUTION_POINT_MOST: usize = 64;

// The longest text a contributed thing is told by.
const ABOUT_MOST: usize = 2000;

// Where a service's repository keeps what a built-in names, beside its manifest: its tools' folders, its skills'
// folders and the holder line its deployment leaves in every brain (docs/catalogue.md, 「Built-in extensions」).
const TOOLS: &str = "tools";
const SKILLS: &str = "skills";
const HOLDER: &str = "deploy/brain-holder.toml";

// The publisher a service that names none publishes under: the platform's own.
const DEFAULT_PUBLISHER: &str = "bmo";

/// What a built-in contributes, by contribution point: each a list of the names the service gives what it
/// contributes, since nothing of a built-in travels in a bundle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub tools: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub apps: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub skills: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub mcp_servers: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub memory_packs: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub personas: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub system_prompts: Vec<String>,
}

impl Contributes {
  fn every(&self) -> [(&str, &Vec<String>); 7] {
    [
      ("tools", &self.tools),
      ("apps", &self.apps),
      ("skills", &self.skills),
      ("mcp_servers", &self.mcp_servers),
      ("memory_packs", &self.memory_packs),
      ("personas", &self.personas),
      ("system_prompts", &self.system_prompts),
    ]
  }
}

/// The manifest as a service writes it in its own repository.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
  name: String,
  #[serde(default)]
  display_name: Option<Text>,
  #[serde(default)]
  description: Option<Text>,
  #[serde(default)]
  publisher: Option<String>,
  #[serde(default)]
  version: Option<String>,
  #[serde(default)]
  icon: Option<String>,
  #[serde(default)]
  icon_name: Option<String>,
  #[serde(default)]
  categories: Vec<String>,
  #[serde(default)]
  repository: Option<String>,
  #[serde(default)]
  engines: BTreeMap<String, String>,
  #[serde(default)]
  dependencies: Vec<String>,
  #[serde(default)]
  contributes: Contributes,
}

/// A service's record as it stands beside the catalogues: what a screen shows the built-in by, and what it
/// contributes. Its texts stand by locale as a shared item's do, the language it was declared in first.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltIn {
  pub name: String,
  pub publisher: String,
  pub title: String,
  pub description: String,
  pub language: String,
  pub titles: BTreeMap<String, String>,
  pub descriptions: BTreeMap<String, String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon_svg: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon_name: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub categories: Vec<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub version: Option<String>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub engines: BTreeMap<String, String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub dependencies: Vec<String>,
  pub contributes: Contributes,
  /// What each contributed thing is, by point and then by name, as the service's own files say it: a tool by its
  /// entries, an app and a skill by their descriptions, a lesson by its text. A thing none of them tells is left out.
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub about: BTreeMap<String, BTreeMap<String, String>>,
  /// The lessons its holder line leaves in every brain, those its `memory_packs` name.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub memories: Vec<PackedMemory>,
  /// The service that declared it, which its deployment names.
  pub service: String,
  pub declared_at: u64,
}

// An extension's name: the app key it stands under on the delegation chain, so that one switch gates what the
// service's own app gates — its screens, and the tools and servers that stand under that key.
fn name_fault(name: &str) -> Result<(), String> {
  let good = name.len() <= NAME_MOST
    && name.starts_with(|first: char| first.is_ascii_lowercase())
    && name.chars().all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-');

  if good {
    Ok(())
  } else {
    Err(format!(
      "{name:?} is no extension's name; it is 1 to {NAME_MOST} lower-case letters, digits and `-`"
    ))
  }
}

// What a built-in contributes is named, not carried: a tool's entry, a screen, a skill, a server, a lesson key.
fn word_fault(point: &str, word: &str) -> Result<(), String> {
  let good = !word.is_empty()
    && word.len() <= CONTRIBUTED_MOST
    && word
      .chars()
      .all(|one| one.is_ascii_alphanumeric() || matches!(one, '-' | '_' | '.' | ':' | '/' | ' ' | ','));

  if good {
    Ok(())
  } else {
    Err(format!(
      "its contributes.{point} names {word:?}, which is no name of a thing contributed"
    ))
  }
}

/// The folder the built-in records stand in, beside the companies' catalogues.
pub fn folder(data_root: &Path) -> PathBuf {
  data_root.join("tool-host").join(BUILT_IN)
}

fn record_file(data_root: &Path, name: &str) -> PathBuf {
  folder(data_root).join(format!("{name}.json"))
}

/// A service's `bmo-extension.toml` read and checked, with the icon's text where the manifest names a file beside
/// it (docs/catalogue.md, 「Built-in extensions」). Nothing is written; `service` is who declares it.
pub fn read(manifest: &Path, service: &str) -> Result<BuiltIn, String> {
  let shown = manifest.display();
  let text = fs::read_to_string(manifest).map_err(|why| format!("{shown}: {why}"))?;
  let file: File = toml::from_str(&text).map_err(|why| format!("{shown}: {why}"))?;

  name_fault(&file.name)?;

  if let Some(publisher) = file.publisher.as_deref().filter(|publisher| !publisher_name(publisher)) {
    return Err(format!("{shown}: {publisher:?} is no publisher's name"));
  }

  if let Some(icon_name) = file.icon_name.as_deref().filter(|icon| !crate::extension::icon_name_ok(icon)) {
    return Err(format!(
      "{shown}: the icon name {icon_name:?} is 1 to 64 lower-case letters, digits and `-`"
    ));
  }

  if let Some(version) = file.version.as_deref().filter(|version| version.is_empty() || version.len() > 64)
  {
    return Err(format!("{shown}: the version {version:?} is 1 to 64 characters"));
  }

  if let Some(category) = file.categories.iter().find(|one| !CATEGORIES.contains(&one.as_str())) {
    return Err(format!("{shown}: {category:?} is no category; it is one of {}", CATEGORIES.join(", ")));
  }

  if let Some(repository) =
    file.repository.as_deref().filter(|repository| !repository.starts_with("https://"))
  {
    return Err(format!("{shown}: the repository {repository:?} is no https address"));
  }

  if let Some(dependency) = file.dependencies.iter().find(|one| !dependency_name(one)) {
    return Err(format!("{shown}: the dependency {dependency:?} is <publisher>.<name>"));
  }

  let mut contributed = 0;

  for (point, words) in file.contributes.every() {
    if words.len() > CONTRIBUTION_POINT_MOST {
      return Err(format!("{shown}: contributes.{point} names more than {CONTRIBUTION_POINT_MOST} things"));
    }

    contributed += words.len();

    if contributed > CONTRIBUTIONS_MOST {
      return Err(format!("{shown}: it names more than {CONTRIBUTIONS_MOST} things in all"));
    }

    for word in words {
      word_fault(point, word)?;
    }
  }

  if contributed == 0 {
    return Err(format!("{shown}: it contributes nothing"));
  }

  let icon_svg = match file.icon.as_deref() {
    None => None,
    Some(icon) if !icon.ends_with(".svg") => {
      return Err(format!("{shown}: the icon {icon:?} is no SVG file"));
    }
    Some(icon) if icon.contains('/') || icon.contains("..") => {
      return Err(format!("{shown}: the icon {icon:?} is a file beside the manifest, not a path"));
    }
    Some(icon) => {
      let beside = manifest.with_file_name(icon);

      Some(fs::read_to_string(&beside).map_err(|why| format!("{}: {why}", beside.display()))?)
    }
  };

  for one in file.display_name.iter().chain(file.description.iter()) {
    one.faults().map_err(|why| format!("{shown}: {why}"))?;
  }

  // A built-in's own words are written in the platform's language, the one a plain text is read in.
  let language = crate::catalogue::FALLBACK_LANGUAGE.to_owned();
  let title = file.display_name.clone().unwrap_or_else(|| file.name.clone().into());
  let description = file.description.clone().unwrap_or_default();

  let beside = manifest.parent().unwrap_or_else(|| Path::new("."));
  let memories = holder_lessons(beside, &file.contributes.memory_packs);
  let about = about(beside, &file.name, description.one(), &file.contributes, &memories);

  Ok(BuiltIn {
    name: file.name,
    publisher: file.publisher.unwrap_or_else(|| DEFAULT_PUBLISHER.to_owned()),
    titles: title.by_locale(&language),
    descriptions: description.by_locale(&language),
    title: title.in_locale(&language).unwrap_or_else(|| title.one()).to_owned(),
    description: description.in_locale(&language).unwrap_or_else(|| description.one()).to_owned(),
    language,
    icon_svg,
    icon_name: file.icon_name,
    categories: file.categories,
    repository: file.repository,
    version: file.version,
    engines: file.engines,
    dependencies: file.dependencies,
    contributes: file.contributes,
    about,
    memories,
    service: service.to_owned(),
    declared_at: now_ms(),
  })
}

// The holder line as the service's deployment declares it: the lessons it leaves in every brain.
#[derive(Deserialize)]
struct HolderFile {
  #[serde(default)]
  memory: Vec<HolderRow>,
}

#[derive(Deserialize)]
struct HolderRow {
  key: String,
  #[serde(rename = "type", default = "tip")]
  kind: String,
  text: String,
  #[serde(default)]
  recall_condition: String,
  #[serde(default)]
  importance: Option<u8>,
}

fn tip() -> String {
  "tip".to_owned()
}

// The lessons of the service's holder line its manifest names, in the order it names them; none where the
// service keeps no holder line beside its manifest or it does not read.
fn holder_lessons(beside: &Path, named: &[String]) -> Vec<PackedMemory> {
  let Some(file) = fs::read_to_string(beside.join(HOLDER))
    .ok()
    .and_then(|text| toml::from_str::<HolderFile>(&text).ok())
  else {
    return Vec::new();
  };

  named
    .iter()
    .filter_map(|key| file.memory.iter().find(|row| &row.key == key))
    .map(|row| PackedMemory {
      key: row.key.clone(),
      kind: if row.kind == "check" { "check".to_owned() } else { "tip".to_owned() },
      text: row.text.trim().to_owned(),
      recall_condition: row.recall_condition.trim().to_owned(),
      importance: row.importance.filter(|one| (1..=10).contains(one)),
    })
    .filter(|lesson| !lesson.text.is_empty())
    .collect()
}

// What each contributed thing is, read off the service's own files beside its manifest: a tool by the entries its
// `tool.toml` serves, an app by the description of the tool that declares it (the extension's own for the app
// the extension is), a skill by its front matter's description, a lesson by its text. Nothing found tells
// nothing; a manifest is never refused for it.
fn about(
  beside: &Path,
  name: &str,
  description: &str,
  contributes: &Contributes,
  memories: &[PackedMemory],
) -> BTreeMap<String, BTreeMap<String, String>> {
  let tools = beside.join(TOOLS);
  let manifests: Vec<Manifest> = tool_folders(&tools)
    .into_iter()
    .filter_map(|folder| {
      let text = fs::read_to_string(tools.join(&folder).join(MANIFEST)).ok()?;

      Manifest::parse(&text, &folder).ok()
    })
    .collect();

  let tool = |word: &str| {
    let entries: Vec<String> = manifests
      .iter()
      .filter(|one| one.tool.name == word)
      .flat_map(|one| one.entries.iter())
      .chain(manifests.iter().flat_map(|one| one.entries.iter()).filter(|entry| entry.name == word))
      .map(|entry| match entry.title.as_deref() {
        Some(title) if !title.trim().is_empty() => {
          format!("{}: {}", title.trim(), entry.description.trim())
        }
        _ => entry.description.trim().to_owned(),
      })
      .collect();

    Some(entries.join("\n"))
  };
  let app = |word: &str| {
    manifests
      .iter()
      .filter_map(|one| one.app.as_ref())
      .find(|app| app.key == word)
      .map(|app| app.description.one().to_owned())
      .or_else(|| (word == name).then(|| description.to_owned()))
  };
  let skill = |word: &str| {
    fs::read_to_string(beside.join(SKILLS).join(word).join(SKILL))
      .ok()
      .and_then(|text| front_matter_description(&text))
  };
  let lesson = |word: &str| memories.iter().find(|one| one.key == word).map(|one| one.text.clone());

  let mut told = BTreeMap::new();

  for (point, words) in contributes.every() {
    let telling: &dyn Fn(&str) -> Option<String> = match point {
      "tools" => &tool,
      "apps" => &app,
      "skills" => &skill,
      "memory_packs" => &lesson,
      _ => continue,
    };
    let said: BTreeMap<String, String> = words
      .iter()
      .filter_map(|word| {
        let text = telling(word)?.trim().to_owned();

        (!text.is_empty()).then(|| (word.clone(), text.chars().take(ABOUT_MOST).collect()))
      })
      .collect();

    if !said.is_empty() {
      told.insert(point.to_owned(), said);
    }
  }

  told
}

/// The name a service's `bmo-extension.toml` gives its built-in extension, read alone: taking an extension away asks
/// who it was, and nothing else of a manifest whose service is going matters — an icon that no longer stands beside
/// it must not hold the removal up.
pub fn name_of(manifest: &Path) -> Result<String, String> {
  let shown = manifest.display();
  let text = fs::read_to_string(manifest).map_err(|why| format!("{shown}: {why}"))?;
  let file: File = toml::from_str(&text).map_err(|why| format!("{shown}: {why}"))?;

  name_fault(&file.name).map(|()| file.name).map_err(|why| format!("{shown}: {why}"))
}

/// The built-in declared: its record written beside the catalogues and its app's two settings stood on the chain,
/// offered and on where no link says otherwise, so a person or a head switches it off rather than uninstalling it
/// (docs/catalogue.md, 「Built-in extensions」). `check` reads and validates the manifest alone, writing nothing and
/// declaring nothing.
pub fn declare(
  data_root: &Path,
  chain: Option<&Chain>,
  manifest: &Path,
  service: &str,
  check: bool,
  said: &mut Vec<String>,
) -> Result<BuiltIn, String> {
  let built = read(manifest, service)?;

  if check {
    let points = built.contributes.every().into_iter().filter(|(_, ones)| !ones.is_empty()).count();

    said.push(format!("{} is a sound built-in extension, contributing to {points} points", built.name));
    return Ok(built);
  }

  let Some(chain) = chain else {
    return Err(format!(
      "the settings of the app {} could not be declared: no account service is named",
      built.name
    ));
  };

  let app = AppPart {
    key: built.name.clone(),
    name: Text::from(built.title.clone()),
    description: Text::from(if built.description.is_empty() {
      built.title.clone()
    } else {
      built.description.clone()
    }),
    language: Some(built.language.clone()),
    icon: built.icon_name.clone(),
    offered: true,
    on: true,
  };

  said.extend(chain.declare(&app).map_err(|why| format!("the app {}: {why}", built.name))?);

  let into = record_file(data_root, &built.name);

  if let Some(parent) = into.parent() {
    fs::create_dir_all(parent).map_err(|why| format!("{}: {why}", parent.display()))?;
  }

  let written = serde_json::to_string(&built).map_err(|why| why.to_string())?;

  fs::write(&into, written).map_err(|why| format!("{}: {why}", into.display()))?;
  said.push(format!("declared the built-in extension {}", built.name));
  Ok(built)
}

/// The built-in taken away: its record gone and its app's two settings off the chain, which is what a service's
/// removal leaves behind. Where no record stands, it says so and changes nothing.
pub fn withdraw(
  data_root: &Path,
  chain: Option<&Chain>,
  name: &str,
  said: &mut Vec<String>,
) -> Result<(), String> {
  name_fault(name)?;

  if !record_file(data_root, name).is_file() {
    said.push(format!("no built-in extension {name} stands here"));
  }

  let Some(chain) = chain else {
    said.push(format!("no account service is named: the settings of {name} were left be"));
    fs::remove_file(record_file(data_root, name)).ok();
    return Ok(());
  };

  said.extend(chain.withdraw(name).map_err(|why| format!("the app {name}: {why}"))?);
  fs::remove_file(record_file(data_root, name)).ok();
  Ok(())
}

/// Every built-in extension that stands, by name.
pub fn list(data_root: &Path) -> Vec<BuiltIn> {
  let mut found: Vec<BuiltIn> = fs::read_dir(folder(data_root))
    .into_iter()
    .flatten()
    .flatten()
    .filter_map(|entry| entry.path().into_os_string().into_string().ok())
    .filter(|path| path.ends_with(".json"))
    .filter_map(|path| fs::read_to_string(path).ok())
    .filter_map(|text| serde_json::from_str(&text).ok())
    .collect();

  found.sort_by(|one, other| one.name.cmp(&other.name));
  found
}
