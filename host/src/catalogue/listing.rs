//! How a plugin presents itself beside what it holds: its listing, the rules it keeps, and how a publisher's words
//! stand over a manifest's (docs/catalogue.md, 「The listing」).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use super::{FALLBACK_LANGUAGE, Record, language_faults};
use crate::extension::{ICON_NAME_MOST, https_address, icon_name_ok};

/// The most bytes a listing's SVG icon holds.
pub const ICON_SVG_MOST: usize = 64 * 1024;

/// The categories a plugin is listed under, by what it is used for; one naming none is shown with the rest.
pub const LISTING_CATEGORIES: [&str; 9] = [
  "files-documents",
  "communication",
  "productivity",
  "data-analysis",
  "development",
  "design-media",
  "business-operations",
  "research-learning",
  "utilities",
];

// The items of a record a publisher may set, as `listed` names them.
const TITLE: &str = "title";
const DESCRIPTION: &str = "description";
const DETAILS: &str = "details";
const CATEGORY: &str = "category";
const ICON: &str = "icon";
const LINKS: &str = "links";
const DEVELOPER: &str = "developer";

/// How a plugin presents itself beside its name and one-line description.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub category: Option<String>,
  /// The long description by locale.
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub details: BTreeMap<String, String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub icon: Option<ListingIcon>,
  #[serde(default)]
  pub links: Links,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub developer: Option<String>,
}

/// An SVG text, or an icon a screen draws by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingIcon {
  Svg(String),
  Name(String),
}

/// The addresses a listing names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Links {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub documentation: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub support: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub website: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub privacy: Option<String>,
}

pub(crate) fn category_fault(category: &str) -> Result<(), String> {
  if !LISTING_CATEGORIES.contains(&category) {
    return Err(format!("{category:?} is no category; it is one of {}", LISTING_CATEGORIES.join(", ")));
  }

  Ok(())
}

pub(crate) fn links_fault(links: &Links) -> Result<(), String> {
  let every = [&links.documentation, &links.support, &links.website, &links.privacy];

  match every.into_iter().flatten().find(|address| !https_address(address)) {
    Some(address) => Err(format!("the link {address:?} is no https address")),
    None => Ok(()),
  }
}

pub(crate) fn icon_fault(icon: &ListingIcon) -> Result<(), String> {
  match icon {
    ListingIcon::Svg(svg) if svg.len() > ICON_SVG_MOST => {
      Err(format!("the SVG icon holds more than {ICON_SVG_MOST} bytes"))
    }
    ListingIcon::Name(name) if !icon_name_ok(name) => Err(format!(
      "the icon name {name:?} is 1 to {ICON_NAME_MOST} lower-case letters, digits and `-`"
    )),
    _ => Ok(()),
  }
}

// A key that stands in the file, `null` included, as against one left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<Option<T>>, D::Error> {
  Option::deserialize(from).map(Some)
}

/// What a publisher sets of a plugin's listing, texts in one language. A key left out stays as it is; `null` takes
/// away what may be empty.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListingEdit {
  /// The locale the texts are written in, the record's own where it is left out.
  #[serde(default)]
  language: Option<String>,
  #[serde(default)]
  title: Option<String>,
  #[serde(default)]
  description: Option<String>,
  #[serde(default, deserialize_with = "present")]
  details: Option<Option<String>>,
  #[serde(default, deserialize_with = "present")]
  category: Option<Option<String>>,
  #[serde(default, deserialize_with = "present")]
  icon: Option<Option<ListingIcon>>,
  /// The links whole: one it leaves out is taken away.
  #[serde(default)]
  links: Option<Links>,
  #[serde(default, deserialize_with = "present")]
  developer: Option<Option<String>>,
}

impl ListingEdit {
  /// The edit a JSON text holds, held to a listing's rules.
  pub fn read(text: &str) -> Result<Self, String> {
    let edit: Self =
      serde_json::from_str(text).map_err(|why| format!("the listing does not read: {why}"))?;

    edit.faults()?;
    Ok(edit)
  }

  fn faults(&self) -> Result<(), String> {
    language_faults(self.language.as_deref())?;

    let details = self.details.iter().flatten();
    let developer = self.developer.iter().flatten();
    let texts = self.title.iter().chain(&self.description).chain(details).chain(developer);

    if texts.into_iter().any(|text| text.trim().is_empty()) {
      return Err("a listing's text is not empty; `null` takes away what may be".to_owned());
    }

    if let Some(Some(category)) = &self.category {
      category_fault(category)?;
    }

    if let Some(Some(icon)) = &self.icon {
      icon_fault(icon)?;
    }

    self.links.as_ref().map_or(Ok(()), links_fault)
  }

  /// The edit made on the record: what it sets is the publisher's from here on, and where a text of the record's own
  /// language changes, the translations made of the old one are dropped to be made again.
  pub(super) fn apply(&self, record: &mut Record) {
    let own = record.language.clone().unwrap_or_else(|| FALLBACK_LANGUAGE.to_owned());
    let language = self.language.clone().unwrap_or_else(|| own.clone());
    let differs = |texts: &BTreeMap<String, String>, text: &String| texts.get(&language) != Some(text);
    let changed = self.title.as_ref().is_some_and(|text| differs(&record.titles, text))
      || self.description.as_ref().is_some_and(|text| differs(&record.descriptions, text))
      || match &self.details {
        Some(Some(text)) => differs(&record.listing.details, text),
        Some(None) => !record.listing.details.is_empty(),
        None => false,
      };

    // Translations are made from the record's own language, so only a change there leaves them behind.
    if changed && language == own {
      record.machine.remove(&language);

      for locale in std::mem::take(&mut record.machine) {
        record.titles.remove(&locale);
        record.descriptions.remove(&locale);
        record.listing.details.remove(&locale);
      }
    }

    if let Some(title) = &self.title {
      record.titles.insert(language.clone(), title.clone());
      record.listed.insert(TITLE.to_owned());
    }

    if let Some(description) = &self.description {
      record.descriptions.insert(language.clone(), description.clone());
      record.listed.insert(DESCRIPTION.to_owned());
    }

    if let Some(details) = &self.details {
      match details {
        Some(text) => {
          record.listing.details.insert(language.clone(), text.clone());
        }
        None => record.listing.details.clear(),
      }

      record.listed.insert(DETAILS.to_owned());
    }

    if let Some(category) = &self.category {
      record.listing.category.clone_from(category);
      record.listed.insert(CATEGORY.to_owned());
    }

    if let Some(icon) = &self.icon {
      record.listing.icon.clone_from(icon);
      record.listed.insert(ICON.to_owned());
    }

    if let Some(links) = &self.links {
      record.listing.links.clone_from(links);
      record.listed.insert(LINKS.to_owned());
    }

    if let Some(developer) = &self.developer {
      record.listing.developer.clone_from(developer);
      record.listed.insert(DEVELOPER.to_owned());
    }

    record.machine.remove(&language);
    record.settle_text();
  }
}

// The texts by locale a new version writes over what stood, taking their translation marks away.
fn write_over(
  held: &mut BTreeMap<String, String>,
  written: BTreeMap<String, String>,
  record: &mut Vec<String>,
) {
  for (locale, text) in written {
    record.push(locale.clone());
    held.insert(locale, text);
  }
}

/// What a new version's manifest says of the plugin written on the record, but for what the publisher set.
pub(super) fn fill(
  record: &mut Record,
  titles: BTreeMap<String, String>,
  descriptions: BTreeMap<String, String>,
  listing: Option<Listing>,
) {
  let listed = record.listed.clone();
  let open = |item: &str| !listed.contains(item);
  let mut written = Vec::new();

  if open(TITLE) {
    write_over(&mut record.titles, titles, &mut written);
  }

  if open(DESCRIPTION) {
    write_over(&mut record.descriptions, descriptions, &mut written);
  }

  if let Some(listing) = listing {
    if open(DETAILS) {
      write_over(&mut record.listing.details, listing.details, &mut written);
    }

    if open(CATEGORY) && listing.category.is_some() {
      record.listing.category = listing.category;
    }

    if open(ICON) && listing.icon.is_some() {
      record.listing.icon = listing.icon;
    }

    if open(LINKS) && listing.links != Links::default() {
      record.listing.links = listing.links;
    }

    if open(DEVELOPER) && listing.developer.is_some() {
      record.listing.developer = listing.developer;
    }
  }

  for locale in written {
    record.machine.remove(&locale);
  }
}

/// Whether the publisher set the plugin's name or one-line description, so the record's language stays theirs.
pub(super) fn holds_text(record: &Record) -> bool {
  record.listed.contains(TITLE) || record.listed.contains(DESCRIPTION)
}

/// A locale's texts set by a person mark them as the publisher's, as an edit of the listing does.
pub(super) fn mark_texts(record: &mut Record, details: bool) {
  record.listed.extend([TITLE.to_owned(), DESCRIPTION.to_owned()]);

  if details {
    record.listed.insert(DETAILS.to_owned());
  }
}
