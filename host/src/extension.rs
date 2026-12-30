//! An item's extension manifest, `bmo-extension.toml` at its bundle's root (docs/catalogue.md, 「The extension
//! manifest」): the item described as an extension, and what it contributes checked against what the bundle carries.

use std::collections::BTreeMap;

use bmo_tool::manifest::{MANIFEST, Text};
use serde::{Deserialize, Serialize};

use crate::catalogue::listing::{category_fault, links_fault};
use crate::catalogue::picture::{self, Gathered, PICTURES_MOST, Use};
use crate::catalogue::{
  Bundle, Links, Listing, ListingIcon, MCP, MEMORY_PACK, PERSONA, PROMPT, SKILL, VOICE,
};

/// The manifest's file at a bundle's root.
pub const EXTENSION: &str = "bmo-extension.toml";

/// What a bundle's manifest says its item is, read before the kind file: the name it gives and the texts it gives
/// over the kind file's own, which a memory pack standing alone has none other than.
#[derive(Clone, Debug)]
pub struct Declared {
  pub name: String,
  pub display_name: Option<Text>,
  pub description: Option<Text>,
  pub contributes: Contributes,
}

// The bounds a manifest keeps.
const PUBLISHER_MOST: usize = 64;
pub(crate) const VERSION_MOST: usize = 64;
pub(crate) const ICON_NAME_MOST: usize = 64;
/// The categories an extension may list itself under, the kinds the store carries.
pub const CATEGORIES: [&str; 8] =
  ["persona", "memory-pack", "system-prompt", "tool", "app", "skill", "mcp", "voice"];

/// How one kind stands in a bundle (docs/catalogue.md, 「Kinds」 and 「The extension manifest」): the file that names
/// it, the folder an item of it stands in among several, none where it stands at the root alone, and the points it
/// is contributed under.
pub(crate) struct Shape {
  pub kind: &'static str,
  pub file: &'static str,
  pub folder: Option<&'static str>,
  points: &'static [&'static str],
}

pub(crate) const SHAPES: [Shape; 7] = [
  Shape {
    kind: "app",
    file: MANIFEST,
    folder: Some("apps"),
    points: &["tools", "apps"],
  },
  Shape {
    kind: "skill",
    file: SKILL,
    folder: Some("skills"),
    points: &["skills"],
  },
  Shape {
    kind: "mcp",
    file: MCP,
    folder: Some("mcp"),
    points: &["mcp_servers"],
  },
  Shape {
    kind: "persona",
    file: PERSONA,
    folder: Some("personas"),
    points: &["personas"],
  },
  Shape {
    kind: "system-prompt",
    file: PROMPT,
    folder: Some("prompts"),
    points: &["system_prompts"],
  },
  Shape {
    kind: "voice",
    file: VOICE,
    folder: Some("voices"),
    points: &["voices"],
  },
  Shape {
    kind: "memory-pack",
    file: MEMORY_PACK,
    folder: None,
    points: &["memory_packs"],
  },
];

/// An item standing in its own folder among a bundle's, as the manifest names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Foldered<'a> {
  pub kind: &'static str,
  /// The folder, and the name it is filed under in it.
  pub folder: &'a str,
  pub name: &'a str,
}

// `<folder>/<name>/<file>` of one of the kinds that stand in folders.
fn foldered(path: &str) -> Option<Foldered<'_>> {
  let (folder, file) = path.rsplit_once('/')?;
  let (kind_folder, name) = folder.split_once('/')?;
  let shape = SHAPES.iter().find(|shape| shape.folder == Some(kind_folder) && shape.file == file)?;

  (!name.is_empty() && !name.contains('/')).then_some(Foldered {
    kind: shape.kind,
    folder,
    name,
  })
}

impl Contributes {
  /// The items the manifest files in folders, each once and in the order first named; none for a bundle of one item
  /// at its root.
  pub(crate) fn folders(&self) -> Vec<Foldered<'_>> {
    let mut found: Vec<Foldered> = Vec::new();

    for (_, paths) in self.every() {
      for one in paths.iter().filter_map(|path| foldered(path)) {
        if !found.contains(&one) {
          found.push(one);
        }
      }
    }

    found
  }
}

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
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub voices: Vec<String>,
}

impl Contributes {
  pub(crate) fn every(&self) -> [(&str, &Vec<String>); 8] {
    [
      ("tools", &self.tools),
      ("apps", &self.apps),
      ("skills", &self.skills),
      ("mcp_servers", &self.mcp_servers),
      ("memory_packs", &self.memory_packs),
      ("personas", &self.personas),
      ("system_prompts", &self.system_prompts),
      ("voices", &self.voices),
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
  pictures: Vec<String>,
  #[serde(default)]
  icon_name: Option<String>,
  #[serde(default)]
  categories: Vec<String>,
  #[serde(default)]
  category: Option<String>,
  #[serde(default)]
  details: Option<Text>,
  #[serde(default)]
  links: Links,
  #[serde(default)]
  developer: Option<String>,
  #[serde(default)]
  repository: Option<String>,
  #[serde(default)]
  engines: BTreeMap<String, String>,
  #[serde(default)]
  dependencies: Vec<String>,
  #[serde(default)]
  pack: Vec<String>,
  #[serde(default)]
  adult: bool,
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
  /// The path of the icon the bundle holds, and its text where it is an SVG.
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
  pub category: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub details: Option<Text>,
  #[serde(default)]
  pub links: Links,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub developer: Option<String>,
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
  /// Whether the maker says the item is for adults.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub adult: bool,
  pub contributes: Contributes,
}

impl Extension {
  /// The listing the manifest gives with the pictures read of it, plain texts read in `language`; none where it says
  /// nothing of one.
  pub(crate) fn listing(&self, language: &str, gathered: &Gathered) -> Option<Listing> {
    let named = || self.icon_name.clone().map(ListingIcon::Name);
    let listing = Listing {
      category: self.category.clone(),
      details: self.details.as_ref().map(|text| text.by_locale(language)).unwrap_or_default(),
      icon: gathered.icon.clone().or_else(named),
      pictures: gathered.pictures.clone(),
      links: self.links.clone(),
      developer: self.developer.clone(),
    };

    (listing != Listing::default()).then_some(listing)
  }
}

/// What a manifest may say of its listing beside its icon file, held to a listing's rules.
pub(crate) fn listing_faults(
  category: Option<&str>,
  details: Option<&Text>,
  links: &Links,
) -> Result<(), String> {
  category.map_or(Ok(()), category_fault)?;
  details.map_or(Ok(()), Text::faults)?;
  links_fault(links)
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
    contributes: file.contributes,
  }))
}

/// The bundle's extension manifest read and checked against the item of `kind` named `name` it carries, or the plugin
/// of that name where it files its items in folders, none where it carries none (docs/catalogue.md, 「The extension manifest」).
pub(crate) fn read(
  bundle: &Bundle,
  kind: &str,
  name: &str,
) -> Result<Option<(Extension, Gathered)>, String> {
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

  listing_faults(file.category.as_deref(), file.details.as_ref(), &file.links)
    .map_err(|why| format!("its {EXTENSION}: {why}"))?;

  let gathered = pictures_of(bundle, file.icon.as_deref(), &file.pictures)?;
  let icon_svg = match &gathered.icon {
    Some(ListingIcon::Svg(svg)) => Some(svg.clone()),
    _ => None,
  };

  if file.contributes.folders().is_empty() {
    contributions_faults(bundle, kind, &file.contributes)?;
  } else {
    folder_faults(bundle, &file.contributes)?;
  }

  let extension = Extension {
    name: file.name,
    display_name: file.display_name,
    description: file.description,
    publisher: file.publisher,
    version: file.version,
    icon: file.icon,
    icon_svg,
    icon_name: file.icon_name,
    categories: file.categories,
    category: file.category,
    details: file.details,
    links: file.links,
    developer: file.developer,
    repository: file.repository,
    engines: file.engines,
    dependencies: file.dependencies,
    pack: file.pack,
    adult: file.adult,
    contributes: file.contributes,
  };

  Ok(Some((extension, gathered)))
}

// The icon and introduction pictures the manifest names, read from the bundle.
fn pictures_of(bundle: &Bundle, icon: Option<&str>, pictures: &[String]) -> Result<Gathered, String> {
  let mut gathered = Gathered::default();

  if let Some(path) = icon {
    let what = format!("the icon {path:?} of {EXTENSION}");

    if let Some(bytes) = picture::named(bundle, path, &what)? {
      gathered.set_icon(picture::check(bytes, Use::Icon, &what)?, path);
    }
  }

  if pictures.len() > PICTURES_MOST {
    return Err(format!("picture-too-many: {EXTENSION} names more than {PICTURES_MOST} pictures"));
  }

  for path in pictures {
    let what = format!("the picture {path:?} of {EXTENSION}");

    if let Some(bytes) = picture::named(bundle, path, &what)? {
      gathered.add(picture::check(bytes, Use::Introduction, &what)?, path);
    }
  }

  Ok(gathered)
}

// The file at `path` is one `point` takes.
fn point_fault(point: &str, path: &str) -> Result<(), String> {
  let kind = foldered(path).map(|one| one.kind);
  let takes = SHAPES
    .iter()
    .find(|shape| kind.map_or(shape.file == path, |kind| shape.kind == kind))
    .map_or(&[][..], |shape| shape.points);

  if !takes.contains(&point) {
    return Err(format!(
      "its {EXTENSION} contributes {path:?} as {point}, which names neither that point's <folder>/<name>/<file> nor \
       its file at the root"
    ));
  }

  Ok(())
}

fn held_fault(bundle: &Bundle, path: &str) -> Result<(), String> {
  if !bundle.files.contains_key(path) {
    return Err(format!("its {EXTENSION} contributes {path:?}, which the bundle does not hold"));
  }

  Ok(())
}

// The memory pack at the root is contributed wherever the bundle carries it beside what it runs.
fn memory_fault(bundle: &Bundle, contributes: &Contributes) -> Result<(), String> {
  if bundle.files.contains_key(MEMORY_PACK)
    && !contributes.memory_packs.iter().any(|path| path == MEMORY_PACK)
  {
    return Err(format!(
      "its {EXTENSION} does not contribute the bundle's {MEMORY_PACK} as memory_packs"
    ));
  }

  Ok(())
}

// What the manifest contributes held to the one item standing at the bundle's root: every contribution names a file
// the bundle holds there, the item's own kind file stands under the point its kind is put through, and the memory
// pack beside a runnable item stands under its own.
fn contributions_faults(bundle: &Bundle, kind: &str, contributes: &Contributes) -> Result<(), String> {
  let own = SHAPES
    .iter()
    .find(|shape| shape.kind == kind)
    .ok_or_else(|| format!("{kind:?} is no kind an extension contributes through"))?;
  let mut named_own = false;

  for (point, named) in contributes.every() {
    for path in named {
      point_fault(point, path)?;

      if path != own.file && path != MEMORY_PACK {
        return Err(format!(
          "its {EXTENSION} contributes {path:?} as {point}, which is another kind's file; the item at the root has \
           {} as its own",
          own.file
        ));
      }

      held_fault(bundle, path)?;
      named_own |= path == own.file;
    }
  }

  if !named_own {
    return Err(format!("its {EXTENSION} does not contribute the item's own {}", own.file));
  }

  memory_fault(bundle, contributes)
}

// The same for items filed in folders: the root then holds no item's file, so no file is two items'.
fn folder_faults(bundle: &Bundle, contributes: &Contributes) -> Result<(), String> {
  if let Some(shape) = SHAPES
    .iter()
    .find(|shape| shape.folder.is_some() && bundle.files.contains_key(shape.file))
  {
    return Err(format!(
      "the bundle holds {} at its root beside the folders its {EXTENSION} contributes; it is one or the other",
      shape.file
    ));
  }

  for (point, named) in contributes.every() {
    for path in named {
      point_fault(point, path)?;
      held_fault(bundle, path)?;
    }
  }

  let named = contributes.folders();

  if let Some(path) =
    bundle.files.keys().find(|path| foldered(path).is_some_and(|one| !named.contains(&one)))
  {
    return Err(format!("its {EXTENSION} does not contribute the bundle's {path}"));
  }

  memory_fault(bundle, contributes)
}
