//! A plugin's pictures, its icon and its introduction pictures, read and checked in one place (docs/catalogue.md,
//! 「The listing」). A refusal starts with its code, which a screen says the reason by.

use std::collections::BTreeMap;
use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};

use super::{Bundle, ListingIcon};
use crate::records::sha256_hex;

/// The most bytes an SVG icon holds.
const ICON_SVG_MOST: usize = 64 * 1024;
const ICON_RASTER_MOST: usize = 512 * 1024;
const INTRODUCTION_SVG_MOST: usize = 512 * 1024;
pub(super) const INTRODUCTION_RASTER_MOST: usize = 2 * 1024 * 1024;
/// The most introduction pictures a listing holds.
pub(crate) const PICTURES_MOST: usize = 8;
const SIDE_MOST: u32 = 4096;
// The XML reader expands entities without end, so one declaring them refers to few: sixteen references expand to no
// more than a few hundred times the file.
const ENTITY_REFERENCES_MOST: usize = 16;

/// What a picture is used as, which sets how many bytes it may hold.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Use {
  Icon,
  Introduction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureType {
  #[serde(rename = "image/png")]
  Png,
  #[serde(rename = "image/jpeg")]
  Jpeg,
  #[serde(rename = "image/svg+xml")]
  Svg,
}

/// A picture as a listing names it; its bytes are kept under their hash. An SVG may give no size.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
  pub sha256: String,
  #[serde(rename = "type")]
  pub kind: PictureType,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub width: Option<u32>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub height: Option<u32>,
}

/// A picture that holds to the rules, with its bytes.
pub(crate) struct Checked {
  pub picture: Picture,
  pub bytes: Vec<u8>,
}

/// The bytes of pictures read, by their SHA-256.
pub(crate) type Files = BTreeMap<String, File>;

/// One picture's bytes and the path or name it was read from.
#[derive(Clone, Debug)]
pub(crate) struct File {
  pub from: String,
  pub bytes: Vec<u8>,
}

/// The pictures a bundle gives its listing.
#[derive(Default)]
pub(crate) struct Gathered {
  pub icon: Option<ListingIcon>,
  pub pictures: Vec<Picture>,
  pub files: Files,
}

impl Gathered {
  pub fn set_icon(&mut self, checked: Checked, from: &str) {
    let (icon, file) = checked.into_icon(from);

    self.files.extend([file]);
    self.icon = Some(icon);
  }

  pub fn add(&mut self, checked: Checked, from: &str) {
    let file = File {
      from: from.to_owned(),
      bytes: checked.bytes,
    };

    self.files.insert(checked.picture.sha256.clone(), file);
    self.pictures.push(checked.picture);
  }
}

impl Checked {
  /// The picture as an icon: an SVG stands inline as its text.
  pub fn into_icon(self, from: &str) -> (ListingIcon, (String, File)) {
    let icon = match self.picture.kind {
      PictureType::Svg => ListingIcon::Svg(String::from_utf8_lossy(&self.bytes).into_owned()),
      PictureType::Png | PictureType::Jpeg => ListingIcon::Picture(self.picture.clone()),
    };
    let file = File {
      from: from.to_owned(),
      bytes: self.bytes,
    };

    (icon, (self.picture.sha256, file))
  }
}

/// Whether a path names a PNG or JPEG, which a bundle holds among its pictures.
pub(super) fn raster_path(path: &str) -> bool {
  path.rsplit_once('.').is_some_and(|(_, extension)| {
    ["png", "jpg", "jpeg"].iter().any(|one| extension.eq_ignore_ascii_case(one))
  })
}

/// The bytes of a picture named by its path in the bundle, an SVG among its files and a PNG or JPEG among its
/// pictures; none where the bundle was kept as text alone, which holds no PNG or JPEG to name.
pub(crate) fn named(bundle: &Bundle, path: &str, what: &str) -> Result<Option<Vec<u8>>, String> {
  let missing = || format!("picture-missing: {what} is named, and the bundle does not hold it");

  if raster_path(path) {
    let Some(pictures) = &bundle.pictures else {
      return Ok(None);
    };

    return decoded(pictures.get(path).ok_or_else(missing)?, what).map(Some);
  }

  if path
    .rsplit_once('.')
    .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("svg"))
  {
    let text = bundle.files.get(path).ok_or_else(missing)?;

    return Ok(Some(text.clone().into_bytes()));
  }

  Err(format!("picture-unreadable: {what} is no PNG, JPG or SVG file"))
}

pub(crate) fn decoded(base64: &str, what: &str) -> Result<Vec<u8>, String> {
  STANDARD
    .decode(base64)
    .map_err(|why| format!("picture-unreadable: {what} is not base64: {why}"))
}

/// The bytes read as a picture used so, refused where they are none or hold more than it may.
pub(crate) fn check(bytes: Vec<u8>, used: Use, what: &str) -> Result<Checked, String> {
  let raster = match image::guess_format(&bytes) {
    Ok(ImageFormat::Png) => Some((ImageFormat::Png, PictureType::Png)),
    Ok(ImageFormat::Jpeg) => Some((ImageFormat::Jpeg, PictureType::Jpeg)),
    _ => None,
  };
  // A file that is neither and no text is of another format, which a smaller copy would not mend.
  if raster.is_none() && std::str::from_utf8(&bytes).is_err() {
    return Err(format!("picture-unreadable: {what} is no PNG, JPG or SVG picture"));
  }

  let most = match (used, raster) {
    (Use::Icon, Some(_)) => ICON_RASTER_MOST,
    (Use::Icon, None) => ICON_SVG_MOST,
    (Use::Introduction, Some(_)) => INTRODUCTION_RASTER_MOST,
    (Use::Introduction, None) => INTRODUCTION_SVG_MOST,
  };

  if bytes.len() > most {
    return Err(format!("picture-too-large: {what} holds more than {most} bytes"));
  }

  let (kind, size) = match raster {
    Some((format, kind)) => (kind, Some(raster_size(&bytes, format, what)?)),
    None => (PictureType::Svg, svg_size(&bytes, what)?),
  };

  if size.is_some_and(|(width, height)| width > SIDE_MOST || height > SIDE_MOST) {
    return Err(format!("picture-too-large: {what} has a side of more than {SIDE_MOST} pixels"));
  }

  let picture = Picture {
    sha256: sha256_hex(&bytes),
    kind,
    width: size.map(|(width, _)| width),
    height: size.map(|(_, height)| height),
  };

  Ok(Checked { picture, bytes })
}

// The size a PNG or JPEG declares, the whole of it decoded where neither side is past the most.
fn raster_size(bytes: &[u8], format: ImageFormat, what: &str) -> Result<(u32, u32), String> {
  let unreadable = |why: image::ImageError| format!("picture-unreadable: {what} does not decode: {why}");
  let size = ImageReader::with_format(Cursor::new(bytes), format)
    .into_dimensions()
    .map_err(unreadable)?;

  if size.0 <= SIDE_MOST && size.1 <= SIDE_MOST {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);

    reader.limits(Limits::default());
    reader.decode().map_err(unreadable)?;
  }

  Ok(size)
}

// The size an SVG's root states in pixels, where it states both.
fn svg_size(bytes: &[u8], what: &str) -> Result<Option<(u32, u32)>, String> {
  let unreadable = |why: &str| format!("picture-unreadable: {what} is no PNG, JPG or SVG picture: {why}");
  let text = std::str::from_utf8(bytes).map_err(|_| unreadable("it is not UTF-8 text"))?;

  if text.contains("<!ENTITY") && text.matches('&').count() > ENTITY_REFERENCES_MOST {
    return Err(unreadable("it declares entities and refers to too many"));
  }

  let options = roxmltree::ParsingOptions {
    allow_dtd: true,
    ..Default::default()
  };
  let document =
    roxmltree::Document::parse_with_options(text, options).map_err(|why| unreadable(&why.to_string()))?;
  let root = document.root_element();

  if root.tag_name().name() != "svg" {
    return Err(unreadable("its root is no svg element"));
  }

  let pixels = |side: &str| {
    let written = root.attribute(side)?.trim();
    let number: f64 = written.strip_suffix("px").unwrap_or(written).trim().parse().ok()?;

    // A float past u32's range saturates, which the side limit then refuses.
    (number.is_finite() && number > 0.0).then(|| number.ceil() as u32)
  };

  Ok(pixels("width").zip(pixels("height")))
}
