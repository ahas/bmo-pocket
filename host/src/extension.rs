//! An item's extension manifest, `bmo-extension.toml` at its bundle's root (docs/catalogue.md, 「The extension
//! manifest」): the item described as an extension, and what it contributes checked against the one item the bundle
//! carries.

use std::collections::BTreeMap;

use bmo_tool::manifest::{MANIFEST, Text};
use serde::{Deserialize, Serialize};

use crate::catalogue::{Bundle, MCP, MEMORY_PACK, PERSONA, PROMPT, SKILL};

/// The manifest's file at a bundle's root.
pub const EXTENSION: &str = "bmo-extension.toml";

/// What a bundle's manifest says its item is, read before the kind file: the name it gives and the texts it gives
/// over the kind file's own, which a memory pack standing alone has none other than.
#[derive(Clone, Debug)]
pub struct Declared {
  pub name: String,
  pub display_name: Option<Text>,
  pub description: Option<Text>,
}

// The bounds a manifest keeps.
const PUBLISHER_MOST: usize = 64;
pub(crate) const VERSION_MOST: usize = 64;
pub(crate) const ICON_NAME_MOST: usize = 64;
/// The categories an extension may list itself under, the seven kinds the store carries.
pub const CATEGORIES: [&str; 7] =
  ["persona", "memory-pack", "system-prompt", "tool", "app", "skill", "mcp"];

/// The kind file each kind puts through its point, and the points it stands under there (docs/catalogue.md,
/// 「Kinds」 and 「The extension manifest」).
const POINTS: [(&str, &str, &[&str]); 6] = [
  ("app", MANIFEST, &["tools", "apps"]),
  ("skill", SKILL, &["skills"]),
  ("mcp", MCP, &["mcp_servers"]),
  ("persona", PERSONA, &["personas"]),
  ("system-prompt", PROMPT, &["system_prompts"]),
  ("memory-pack", MEMORY_PACK, &["memory_packs"]),
];

/// What an extension contributes, by contribution point: each a list of the bundle's paths, or for a built-in of the
/// names its service gives what it contributes, since nothing of a built-in travels in a bundle.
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
  pub(crate) fn every(&self) -> [(&str, &Vec<String>); 7] {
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

pub(crate) fn version_fits(version: &str) -> bool {
  !version.is_empty() && version.len() <= VERSION_MOST
}

pub(crate) fn category_known(category: &str) -> bool {
  CATEGORIES.contains(&category)
}

pub(crate) fn https_address(address: &str) -> bool {
  address.starts_with("https://")
}

/// The manifest as a share reads it.
#[derive(Clone, Debug, Deserialize)]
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
  pack: Vec<String>,
  #[serde(default)]
  contributes: Contributes,
}

/// The manifest as a version keeps it (docs/catalogue.md, 「A version」).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extension {
  pub name: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub display_name: Option<Text>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub description: Option<Text>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub publisher: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub version: Option<String>,
  /// The path of the icon the bundle holds, and its SVG text.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon_svg: Option<String>,
  /// An icon the showing screen draws by name, where the item carries no icon file of its own.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon_name: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub categories: Vec<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository: Option<String>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub engines: BTreeMap<String, String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub dependencies: Vec<String>,
  /// The members of a pack: other extensions this one stands the store for, each `<publisher>.<name>`, which are
  /// installed with it and refused with it where one cannot be (docs/catalogue.md, 「The extension manifest」).
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub pack: Vec<String>,
  pub contributes: Contributes,
}

/// Whether a name an icon is drawn by is one a screen can be asked for: 1 to `ICON_NAME_MOST` lower-case
/// letters, digits and `-`.
pub(crate) fn icon_name_ok(one: &str) -> bool {
  !one.is_empty()
    && one.len() <= ICON_NAME_MOST
    && one.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn publisher_name(name: &str) -> bool {
  name.len() <= PUBLISHER_MOST
    && name.starts_with(|first: char| first.is_ascii_lowercase())
    && name.chars().all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-')
}

// `<publisher>.<name>`, each part a publisher's name's alphabet.
pub fn dependency_name(name: &str) -> bool {
  name
    .split_once('.')
    .is_some_and(|(publisher, item)| publisher_name(publisher) && publisher_name(item))
}

/// What the bundle's extension manifest says its item is, where it carries one (docs/catalogue.md, 「The extension
/// manifest」), read before the kind file, since a memory pack standing alone is named by nothing else.
pub fn declared(bundle: &Bundle) -> Result<Option<Declared>, String> {
  let Some(text) = bundle.files.get(EXTENSION) else {
    return Ok(None);
  };
  let file: File = toml::from_str(text).map_err(|why| format!("its {EXTENSION} does not read: {why}"))?;

  Ok(Some(Declared {
    name: file.name,
    display_name: file.display_name,
    description: file.description,
  }))
}

/// The bundle's extension manifest read and checked against the item of `kind` named `name` it carries, none where it
/// carries none (docs/catalogue.md, 「The extension manifest」).
pub fn read(bundle: &Bundle, kind: &str, name: &str) -> Result<Option<Extension>, String> {
  let Some(text) = bundle.files.get(EXTENSION) else {
    return Ok(None);
  };
  let file: File = toml::from_str(text).map_err(|why| format!("its {EXTENSION} does not read: {why}"))?;

  if file.name != name {
    return Err(format!("its {EXTENSION} names the item {:?}, and the item is {name:?}", file.name));
  }

  if let Some(publisher) = file.publisher.as_deref().filter(|publisher| !publisher_name(publisher)) {
    return Err(format!(
      "its {EXTENSION} names the publisher {publisher:?}, which is no publisher's name"
    ));
  }

  if let Some(version) = file.version.as_deref().filter(|version| !version_fits(version)) {
    return Err(format!(
      "its {EXTENSION} names the version {version:?}; it is 1 to {VERSION_MOST} characters"
    ));
  }

  if let Some(icon) = file.icon_name.as_deref().filter(|icon| !icon_name_ok(icon)) {
    return Err(format!(
      "its {EXTENSION} names the icon name {icon:?}; it is 1 to {ICON_NAME_MOST} lower-case letters, digits and `-`"
    ));
  }

  if let Some(category) = file.categories.iter().find(|category| !category_known(category)) {
    return Err(format!(
      "its {EXTENSION} names the category {category:?}; it is one of {}",
      CATEGORIES.join(", ")
    ));
  }

  if let Some(repository) = file.repository.as_deref().filter(|repository| !https_address(repository)) {
    return Err(format!(
      "its {EXTENSION} names the repository {repository:?}, which is no https address"
    ));
  }

  if let Some(dependency) = file.dependencies.iter().find(|dependency| !dependency_name(dependency)) {
    return Err(format!("its {EXTENSION} names the dependency {dependency:?}; it is <publisher>.<name>"));
  }

  if let Some(member) = file.pack.iter().find(|member| !dependency_name(member)) {
    return Err(format!("its {EXTENSION} names the pack member {member:?}; it is <publisher>.<name>"));
  }

  let icon_svg =
    match file.icon.as_deref() {
      None => None,
      Some(icon) if !icon.ends_with(".svg") => {
        return Err(format!("its {EXTENSION} names the icon {icon:?}, which is no SVG file"));
      }
      Some(icon) => Some(bundle.files.get(icon).cloned().ok_or_else(|| {
        format!("its {EXTENSION} names the icon {icon:?}, which the bundle does not hold")
      })?),
    };

  contributions_faults(bundle, kind, &file.contributes)?;

  Ok(Some(Extension {
    name: file.name,
    display_name: file.display_name,
    description: file.description,
    publisher: file.publisher,
    version: file.version,
    icon: file.icon,
    icon_svg,
    icon_name: file.icon_name,
    categories: file.categories,
    repository: file.repository,
    engines: file.engines,
    dependencies: file.dependencies,
    pack: file.pack,
    contributes: file.contributes,
  }))
}

// What the manifest contributes held to the one item the bundle carries: every contribution names a file the bundle
// holds at its root, each root file stands only under the point of the kind it names, the item's own kind file
// stands under the point its kind is put through, and the memory pack beside a runnable item stands under its own.
fn contributions_faults(bundle: &Bundle, kind: &str, contributes: &Contributes) -> Result<(), String> {
  let points: [(&str, &Vec<String>); 7] = [
    ("tools", &contributes.tools),
    ("apps", &contributes.apps),
    ("skills", &contributes.skills),
    ("mcp_servers", &contributes.mcp_servers),
    ("personas", &contributes.personas),
    ("system_prompts", &contributes.system_prompts),
    ("memory_packs", &contributes.memory_packs),
  ];
  let (_, own_file, own_points) = POINTS
    .iter()
    .find(|(named, _, _)| *named == kind)
    .ok_or_else(|| format!("{kind:?} is no kind an extension contributes through"))?;
  let mut named_own = false;

  for (point, named) in points {
    for path in named {
      let takes = POINTS
        .iter()
        .find(|(_, file, _)| *file == path.as_str())
        .map_or(&[][..], |(_, _, takes)| takes);

      if !takes.contains(&point) {
        return Err(format!(
          "its {EXTENSION} contributes {path:?} as {point}; a bundle carries one item, so its {point} name only the \
           file at its root a {kind} puts through it"
        ));
      }

      if path != *own_file && path != MEMORY_PACK {
        return Err(format!(
          "its {EXTENSION} contributes {path:?} as {point}, which is another kind's file; a bundle carries one \
           item, whose own kind file is {own_file}"
        ));
      }

      if !bundle.files.contains_key(path) {
        return Err(format!("its {EXTENSION} contributes {path:?}, which the bundle does not hold"));
      }

      named_own |= path == *own_file && own_points.contains(&point);
    }
  }

  if !named_own {
    return Err(format!("its {EXTENSION} does not contribute the item's own {own_file}"));
  }

  if *own_file != MEMORY_PACK
    && bundle.files.contains_key(MEMORY_PACK)
    && !contributes.memory_packs.iter().any(|path| path == MEMORY_PACK)
  {
    return Err(format!(
      "its {EXTENSION} does not contribute the bundle's {MEMORY_PACK} as memory_packs"
    ));
  }

  Ok(())
}
