//! A repository written for another coding tool, which holds no manifest of ours and no kind file at its root, read
//! as one plugin of its skills; and what any bundle holds that has no place here, so that it is said before an install
//! and never run (docs/catalogue.md, 「Kinds」).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bmo_tool::manifest::Text;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::Bundle;
use super::bundle::{LeftOut, Plugin, plugin_name, plugin_of, read_foldered};
use super::listing::{Links, Listing};
use super::picture::{self, Gathered, PICTURES_MOST, Use};
use super::{FALLBACK_LANGUAGE, KIND_FILES, MEMORY_PACK, SKILL};
use crate::extension::https_address;

const CLAUDE_PLUGIN: &str = ".claude-plugin/plugin.json";
const CLAUDE_MARKETPLACE: &str = ".claude-plugin/marketplace.json";
const CODEX_PLUGIN: &str = ".codex-plugin/plugin.json";
const HOOKS: &str = "hooks/hooks.json";

/// Our category for each one another tool's manifest writes.
const CATEGORIES: [(&str, &str); 10] = [
  ("developer tools", "development"),
  ("coding", "development"),
  ("productivity", "productivity"),
  ("communication", "communication"),
  ("design", "design-media"),
  ("data & analytics", "data-analysis"),
  ("business & operations", "business-operations"),
  ("research", "research-learning"),
  ("education", "research-learning"),
  ("utilities", "utilities"),
];

#[derive(Default, Deserialize)]
struct PluginFile {
  name: Option<String>,
  description: Option<String>,
  #[serde(default)]
  interface: Interface,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Interface {
  display_name: Option<String>,
  short_description: Option<String>,
  long_description: Option<String>,
  developer_name: Option<String>,
  category: Option<String>,
  #[serde(rename = "websiteURL")]
  website: Option<String>,
  #[serde(rename = "supportURL")]
  support: Option<String>,
  #[serde(rename = "privacyPolicyURL")]
  privacy: Option<String>,
  composer_icon: Option<String>,
  /// Read leniently: what is not a path is left out, never a reason to refuse the repository.
  #[serde(default)]
  screenshots: Value,
}

#[derive(Default, Deserialize)]
struct Marketplace {
  #[serde(default)]
  plugins: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
  name: String,
  #[serde(default)]
  source: Value,
}

fn json<T: DeserializeOwned + Default>(bundle: &Bundle, path: &str) -> Result<T, String> {
  bundle.files.get(path).map_or_else(
    || Ok(T::default()),
    |text| serde_json::from_str(text).map_err(|why| format!("its {path} does not read: {why}")),
  )
}

fn skill_folders(bundle: &Bundle) -> impl Iterator<Item = &str> {
  bundle.files.keys().filter_map(|path| {
    let folder = path.strip_suffix(SKILL)?.strip_suffix('/')?;
    let name = folder.strip_prefix("skills/")?;

    (!name.contains('/')).then_some(folder)
  })
}

/// Whether the bundle holds a skill in a folder of its own.
pub(super) fn holds_skills(bundle: &Bundle) -> bool {
  skill_folders(bundle).next().is_some()
}

// The names of the plugins a marketplace keeps in folders of their own, below the repository's root.
fn kept_below(market: Marketplace) -> Vec<String> {
  market
    .plugins
    .into_iter()
    .filter(|one| {
      one
        .source
        .as_str()
        .is_some_and(|source| !source.trim_start_matches("./").trim_matches(['.', '/']).is_empty())
    })
    .map(|one| one.name)
    .collect()
}

// A name in a plugin's alphabet made of one written in another.
fn slug(written: &str) -> Option<String> {
  let spelled: String = written
    .to_ascii_lowercase()
    .chars()
    .map(|one| if one.is_ascii_alphanumeric() || one == '_' { one } else { '-' })
    .collect();
  let name: String = spelled
    .trim_start_matches(|first: char| !first.is_ascii_lowercase())
    .chars()
    .take(64)
    .collect();
  let name = name.trim_end_matches('-').to_owned();

  plugin_name(&name).then_some(name)
}

fn said(text: Option<String>) -> Option<String> {
  text.filter(|one| !one.trim().is_empty())
}

// The icon and screenshots an `interface` names; each that does not hold to a picture's rules is left out.
fn pictures(bundle: &Bundle, interface: &Interface) -> Gathered {
  let read = |path: &str, used: Use| {
    let path = path.trim_start_matches("./");
    let bytes = picture::named(bundle, path, path).ok().flatten()?;

    Some((picture::check(bytes, used, path).ok()?, path.to_owned()))
  };
  let mut gathered = Gathered::default();

  if let Some((icon, path)) = interface.composer_icon.as_deref().and_then(|path| read(path, Use::Icon)) {
    gathered.set_icon(icon, &path);
  }

  let screenshots = interface.screenshots.as_array().into_iter().flatten().filter_map(Value::as_str);

  for (checked, path) in screenshots.filter_map(|path| read(path, Use::Introduction)).take(PICTURES_MOST) {
    gathered.add(checked, &path);
  }

  gathered
}

// The listing an `interface` gives with its pictures; what does not hold to a listing's rules is left out of it.
fn listing(interface: Interface, gathered: &Gathered, language: &str) -> Option<Listing> {
  let link = |address: Option<String>| address.filter(|one| https_address(one));
  let category = interface.category.and_then(|written| {
    let written = written.to_lowercase();

    CATEGORIES
      .iter()
      .find(|(theirs, ours)| written == *theirs || written == *ours)
      .map(|(_, ours)| (*ours).to_owned())
  });
  let listing = Listing {
    category,
    details: said(interface.long_description)
      .map(|text| BTreeMap::from([(language.to_owned(), text)]))
      .unwrap_or_default(),
    icon: gathered.icon.clone(),
    pictures: gathered.pictures.clone(),
    links: Links {
      documentation: None,
      support: link(interface.support),
      website: link(interface.website),
      privacy: link(interface.privacy),
    },
    developer: said(interface.developer_name),
  };

  (listing != Listing::default()).then_some(listing)
}

/// The repository read as one plugin of every `skills/<name>/SKILL.md` it holds; its names and texts are the Codex
/// manifest's `interface`, then the Claude manifest's, then the repository's name.
pub(super) fn read(
  scratch: &Path,
  bundle: &Bundle,
  language: Option<&str>,
  repository_name: Option<&str>,
) -> Result<Plugin, String> {
  let below = kept_below(json(bundle, CLAUDE_MARKETPLACE)?);

  if below.len() > 1 {
    return Err(format!(
      "the repository keeps several plugins in folders of their own ({}); name one of them by its folder",
      below.join(", ")
    ));
  }

  let folders: BTreeSet<&str> = skill_folders(bundle).collect();

  if folders.is_empty() {
    let files: Vec<&str> = KIND_FILES.iter().map(|(_, file)| *file).collect();

    return Err(format!(
      "the bundle holds none of {} and {MEMORY_PACK} at its root, and no skills/<name>/{SKILL}",
      files.join(", ")
    ));
  }

  let claude: PluginFile = json(bundle, CLAUDE_PLUGIN)?;
  let codex: PluginFile = json(bundle, CODEX_PLUGIN)?;
  let repository_name = repository_name.map(str::to_owned);
  let name = [&claude.name, &codex.name, &repository_name]
    .into_iter()
    .flatten()
    .find_map(|written| slug(written))
    .ok_or_else(|| "the repository names no plugin".to_owned())?;
  let interface = codex.interface;
  let title = said(interface.display_name.clone())
    .or_else(|| said(claude.name))
    .or_else(|| said(repository_name))
    .unwrap_or_else(|| name.clone());
  let description = said(interface.short_description.clone())
    .or_else(|| said(claude.description))
    .or_else(|| said(codex.description))
    .unwrap_or_default();
  let mut items = Vec::new();

  for folder in folders {
    items.push((folder.to_owned(), read_foldered(scratch, bundle, "skill", folder)?));
  }

  let mut plugin = plugin_of(name, Text::from(title), Text::from(description), items, language)?;

  let gathered = pictures(bundle, &interface);

  plugin.listing = listing(interface, &gathered, language.unwrap_or(FALLBACK_LANGUAGE));
  plugin.files = gathered.files;
  plugin.left_out = left_out(bundle);
  Ok(plugin)
}

// What a JSON file of named things names, under `wrapper` where it wraps them; the file itself is named where it does
// not read as one, so it is never passed over.
fn named_in(text: &str, wrapper: &str, file: &str) -> Vec<String> {
  let read: Option<Map<String, Value>> = serde_json::from_str::<Value>(text)
    .ok()
    .and_then(|value| value.get(wrapper).unwrap_or(&value).as_object().cloned());

  read.map_or_else(|| vec![file.to_owned()], |named| named.keys().cloned().collect())
}

/// The hooks, commands, agents and server declarations a bundle holds where another tool reads them: none is
/// installed or run.
pub(super) fn left_out(bundle: &Bundle) -> Vec<LeftOut> {
  let mut found = Vec::new();

  for (path, text) in &bundle.files {
    let (kind, names) = match path.as_str() {
      HOOKS => ("hook", named_in(text, "hooks", path)),
      ".mcp.json" => ("mcp", named_in(text, "mcpServers", path)),
      ".lsp.json" => ("lsp", named_in(text, "lspServers", path)),
      _ => {
        let Some((kind, name)) = [("command", "commands/"), ("agent", "agents/")]
          .into_iter()
          .find_map(|(kind, folder)| Some((kind, path.strip_prefix(folder)?.strip_suffix(".md")?)))
        else {
          continue;
        };

        (kind, vec![name.to_owned()])
      }
    };

    found.extend(names.into_iter().map(|name| LeftOut {
      kind: kind.to_owned(),
      name,
      path: path.clone(),
    }));
  }

  found
}
