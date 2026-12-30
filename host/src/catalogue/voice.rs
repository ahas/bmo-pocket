//! A voice item's file, `voice.toml` (docs/catalogue.md, 「Kinds」): what a screen shows of the voice, how it is read,
//! and the files a receiver fetches from the maker's repository, none of which the bundle carries.

use std::collections::BTreeSet;

use bmo_tool::manifest::Text;
use serde::{Deserialize, Serialize};

use super::bundle::language_faults;
use super::{VOICE, skill_name};
use crate::extension::https_address;

const REFERENCE_CLIP: &str = "reference.wav";
const MIB: u64 = 1024 * 1024;

/// The files a voice names, each with the most bytes it holds.
const FILES: [(&str, u64); 2] = [(REFERENCE_CLIP, 20 * MIB), ("adapter.safetensors", 100 * MIB)];

/// The longest tag of a spoken language.
const SPEAKS_MOST: usize = 35;

/// What a version's part keeps of a voice for whoever decides to install it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartVoice {
  /// The language the voice speaks.
  pub speaks: String,
  pub source: String,
  pub license: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub license_url: Option<String>,
  pub files: Vec<PartVoiceFile>,
  /// The repository its files are fetched from, none where the file names no origin.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository: Option<String>,
}

/// One file a voice is fetched as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartVoiceFile {
  pub name: String,
  pub bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VoiceFile {
  pub voice: VoiceTable,
  reading: ReadingTable,
  #[serde(default)]
  file: Vec<FileRow>,
  origin: Option<Origin>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VoiceTable {
  pub name: String,
  pub title: Text,
  pub description: Text,
  pub language: Option<String>,
  speaks: String,
  source: String,
  license: String,
  license_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadingTable {
  reference_words: String,
  temperature: Option<f64>,
  top_p: Option<f64>,
  #[serde(rename = "breaths")]
  _breaths: Option<bool>,
  gain_db: Option<f64>,
  speed: Option<f64>,
  pauses: Option<f64>,
  #[serde(default)]
  names: Vec<NameRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameRow {
  written: String,
  latin: Option<String>,
  other: Option<String>,
  #[serde(rename = "address")]
  _address: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRow {
  name: String,
  path: String,
  sha256: String,
  bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
  repository: String,
  commit: String,
}

impl VoiceFile {
  /// The voice a text declares, held to its rules.
  pub(super) fn read(text: &str) -> Result<Self, String> {
    let file: Self = toml::from_str(text).map_err(|why| format!("its {VOICE} does not read: {why}"))?;

    file.voice_faults()?;
    file.reading.faults()?;
    file.file_faults()?;
    file.origin.as_ref().map_or(Ok(()), Origin::faults)?;
    Ok(file)
  }

  fn voice_faults(&self) -> Result<(), String> {
    let voice = &self.voice;

    if !skill_name(&voice.name) {
      return Err(format!("{:?} is no voice's name", voice.name));
    }

    if voice.title.is_empty() || voice.description.is_empty() {
      return Err(format!("the voice {} has no title or no description", voice.name));
    }

    voice.title.faults()?;
    voice.description.faults()?;
    language_faults(voice.language.as_deref())?;

    if voice.speaks.is_empty()
      || voice.speaks.len() > SPEAKS_MOST
      || !voice.speaks.chars().all(|one| one.is_ascii_alphanumeric() || one == '-')
    {
      return Err(format!("the voice {} speaks {:?}, which is no language tag", voice.name, voice.speaks));
    }

    for (key, said) in [("source", &voice.source), ("license", &voice.license)] {
      if said.trim().is_empty() {
        return Err(format!("the voice {} says no {key}", voice.name));
      }
    }

    if let Some(url) = voice.license_url.as_deref().filter(|url| !https_address(url)) {
      return Err(format!(
        "the voice {} names the license address {url:?}, which is no https address",
        voice.name
      ));
    }

    Ok(())
  }

  fn file_faults(&self) -> Result<(), String> {
    let mut named = BTreeSet::new();

    for row in &self.file {
      let Some((_, most)) = FILES.iter().find(|(name, _)| *name == row.name) else {
        return Err(format!("its {VOICE} names the file {:?}, which no voice holds", row.name));
      };

      if !named.insert(row.name.as_str()) {
        return Err(format!("its {VOICE} names the file {:?} twice", row.name));
      }

      if row.path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(format!(
          "its {VOICE} names the path {:?}, which is no path inside the repository",
          row.path
        ));
      }

      if !lower_hex(&row.sha256, 64) {
        return Err(format!(
          "its {VOICE} gives {} a sha256 that is not 64 lower-case hex digits",
          row.name
        ));
      }

      if !(1..=*most).contains(&row.bytes) {
        return Err(format!("{} of a voice holds 1 to {most} bytes", row.name));
      }
    }

    if !named.contains(REFERENCE_CLIP) {
      return Err(format!("its {VOICE} names no {REFERENCE_CLIP}"));
    }

    Ok(())
  }

  /// What its part keeps.
  pub(super) fn shown(self) -> PartVoice {
    PartVoice {
      speaks: self.voice.speaks,
      source: self.voice.source,
      license: self.voice.license,
      license_url: self.voice.license_url,
      files: self
        .file
        .into_iter()
        .map(|row| PartVoiceFile {
          name: row.name,
          bytes: row.bytes,
        })
        .collect(),
      repository: self.origin.map(|origin| origin.repository),
    }
  }
}

impl ReadingTable {
  // The ranges are those the speech server reads a voice by.
  fn faults(&self) -> Result<(), String> {
    if self.reference_words.trim().is_empty() {
      return Err(format!("its {VOICE} gives no reading.reference_words"));
    }

    for (key, given, least, most) in [
      ("temperature", self.temperature, 0.1, 1.0),
      ("top_p", self.top_p, 0.1, 1.0),
      ("gain_db", self.gain_db, -24.0, 24.0),
      ("speed", self.speed, 0.7, 1.5),
      ("pauses", self.pauses, 0.1, 1.0),
    ] {
      if given.is_some_and(|number| !(least..=most).contains(&number)) {
        return Err(format!(
          "its {VOICE} gives a reading.{key} that is not a number from {least} to {most}"
        ));
      }
    }

    let blank = |said: &str| said.trim().is_empty();

    if self.names.iter().any(|name| {
      let readings = [name.latin.as_deref(), name.other.as_deref()];

      blank(&name.written)
        || readings.iter().all(Option::is_none)
        || readings.into_iter().flatten().any(blank)
    }) {
      return Err(format!(
        "each of the reading.names of its {VOICE} gives what is written and a latin or other reading"
      ));
    }

    Ok(())
  }
}

impl Origin {
  fn faults(&self) -> Result<(), String> {
    let word = |word: &str| {
      !matches!(word, "" | "." | "..")
        && word.chars().all(|one| one.is_ascii_alphanumeric() || matches!(one, '.' | '_' | '-'))
    };
    let named = self
      .repository
      .strip_prefix("https://github.com/")
      .and_then(|path| path.split_once('/'))
      .is_some_and(|(owner, name)| word(owner) && word(name));

    if !named {
      return Err(format!(
        "its {VOICE} names the origin {:?}; it is https://github.com/<owner>/<name>",
        self.repository
      ));
    }

    if !lower_hex(&self.commit, 40) {
      return Err(format!("its {VOICE} names an origin.commit that is not 40 lower-case hex digits"));
    }

    Ok(())
  }
}

fn lower_hex(text: &str, length: usize) -> bool {
  text.len() == length && text.chars().all(|one| one.is_ascii_digit() || ('a'..='f').contains(&one))
}
