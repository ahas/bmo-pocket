//! How a plugin presents itself beside what it holds: its listing, the rules it keeps, and how a publisher's words
//! stand over a manifest's (docs/catalogue.md, 「The listing」).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use super::picture::{self, Files, PICTURES_MOST, Picture, Use};
use super::{BUNDLE_MOST, FALLBACK_LANGUAGE, Record, language_faults};
use crate::extension::{ICON_NAME_MOST, https_address, icon_name_ok};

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
const PICTURES: &str = "pictures";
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
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub pictures: Vec<Picture>,
  #[serde(default)]
  pub links: Links,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub developer: Option<String>,
}

impl Listing {
  /// Every picture whose bytes are kept for it: a PNG or JPEG icon and the introduction pictures.
  pub(super) fn kept_pictures(&self) -> impl Iterator<Item = &Picture> {
    let icon = match &self.icon {
      Some(ListingIcon::Picture(picture)) => Some(picture),
      _ => None,
    };

    icon.into_iter().chain(&self.pictures)
  }
}

/// An SVG text, an icon a screen draws by name, or a PNG or JPEG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingIcon {
  Svg(String),
  Name(String),
  Picture(Picture),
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

fn icon_fault(icon: &IconEdit) -> Result<(), String> {
  match icon {
    IconEdit::Svg(svg) => picture::check(svg.clone().into_bytes(), Use::Icon, "the SVG icon").map(drop),
    IconEdit::Name(name) if !icon_name_ok(name) => Err(format!(
      "the icon name {name:?} is 1 to {ICON_NAME_MOST} lower-case letters, digits and `-`"
    )),
    _ => Ok(()),
  }
}

// An icon as an edit gives it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum IconEdit {
  Svg(String),
  Name(String),
  Picture(PictureEdit),
}

// A picture as an edit gives it: new bytes in base64, or the hash of one that stands.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PictureEdit {
  Data(String),
  Sha256(String),
}

/// The pictures of an edit read: what the listing is to name and the bytes of the new ones.
#[derive(Default)]
pub(super) struct Chosen {
  icon: Option<Option<ListingIcon>>,
  pictures: Option<Vec<Picture>>,
  pub files: Files,
}

// The one of `standing` that has the hash an edit keeps.
fn kept<'a>(
  standing: impl Iterator<Item = &'a Picture>,
  sha256: &str,
  what: &str,
) -> Result<Picture, String> {
  standing
    .into_iter()
    .find(|one| one.sha256 == sha256)
    .cloned()
    .ok_or_else(|| format!("picture-missing: {what} keeps {sha256:?}, which the listing does not hold"))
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
  icon: Option<Option<IconEdit>>,
  /// The introduction pictures whole, in order: an empty list takes all away.
  #[serde(default)]
  pictures: Option<Vec<PictureEdit>>,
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

    if self.pictures.as_ref().is_some_and(|pictures| pictures.len() > PICTURES_MOST) {
      return Err(format!("picture-too-many: the listing edit holds more than {PICTURES_MOST} pictures"));
    }

    self.links.as_ref().map_or(Ok(()), links_fault)
  }

  /// The edit's pictures read and held to their rules, a hash naming one of the listings `standing`; nothing is
  /// changed, so a refused edit leaves everything as it was.
  pub(super) fn choose(&self, standing: &[&Listing]) -> Result<Chosen, String> {
    let mut chosen = Chosen::default();
    let mut bytes = 0;
    let mut new = |data: &str, used: Use, what: &str| {
      let checked = picture::check(picture::decoded(data, what)?, used, what)?;

      bytes += checked.bytes.len();

      if bytes > BUNDLE_MOST {
        return Err(format!(
          "picture-too-large: the listing edit's pictures hold more than {BUNDLE_MOST} bytes together"
        ));
      }

      Ok(checked)
    };

    chosen.icon = match &self.icon {
      None => None,
      Some(None) => Some(None),
      Some(Some(IconEdit::Svg(svg))) => Some(Some(ListingIcon::Svg(svg.clone()))),
      Some(Some(IconEdit::Name(name))) => Some(Some(ListingIcon::Name(name.clone()))),
      Some(Some(IconEdit::Picture(PictureEdit::Data(data)))) => {
        let (icon, file) = new(data, Use::Icon, "the icon")?.into_icon("the icon");

        chosen.files.extend([file]);
        Some(Some(icon))
      }
      Some(Some(IconEdit::Picture(PictureEdit::Sha256(sha256)))) => {
        let icons = standing.iter().filter_map(|listing| match &listing.icon {
          Some(ListingIcon::Picture(picture)) => Some(picture),
          _ => None,
        });

        Some(Some(ListingIcon::Picture(kept(icons, sha256, "the icon")?)))
      }
    };

    let Some(edits) = &self.pictures else {
      return Ok(chosen);
    };
    let mut pictures = Vec::new();

    for (at, edit) in edits.iter().enumerate() {
      let what = format!("picture {}", at + 1);

      pictures.push(match edit {
        PictureEdit::Data(data) => {
          let checked = new(data, Use::Introduction, &what)?;
          let file = picture::File {
            from: what,
            bytes: checked.bytes,
          };

          chosen.files.insert(checked.picture.sha256.clone(), file);
          checked.picture
        }
        PictureEdit::Sha256(sha256) => {
          kept(standing.iter().flat_map(|listing| &listing.pictures), sha256, &what)?
        }
      });
    }

    chosen.pictures = Some(pictures);
    Ok(chosen)
  }

  /// The edit made on the record: what it sets is the publisher's from here on, and where a text of the record's own
  /// language changes, the translations made of the old one are dropped to be made again.
  pub(super) fn apply(&self, record: &mut Record, chosen: &Chosen) {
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

    if let Some(icon) = &chosen.icon {
      record.listing.icon.clone_from(icon);
      record.listed.insert(ICON.to_owned());
    }

    if let Some(pictures) = &chosen.pictures {
      record.listing.pictures.clone_from(pictures);
      record.listed.insert(PICTURES.to_owned());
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

    if open(PICTURES) && !listing.pictures.is_empty() {
      record.listing.pictures = listing.pictures;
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
