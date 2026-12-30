//! A plugin of the maker's own items shared into their company's catalogue (docs/catalogue.md, 「Sharing one」):
//! each item's source read from the receiver, filed into one bundle and kept.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use bmo_pocket_client::catalogue::{
  CatalogueApp, CatalogueListingEdit, CataloguePartRef, CatalogueShare, OwnItemQuery,
};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use super::judge::{Asked, Judge, Place, Reader};
use super::refused::Refused;
use super::shop::Shop;
use super::view::{self, MCP, PERSONA, SKILL, VOICE, on_pc};
use super::{
  Bundle, FALLBACK_LANGUAGE, LOCALES, ListingEdit, Record, Share, app_name, keep, owners, review,
  skill_name,
};

const APP: &str = "app";
const APP_FILE: &str = "tool.toml";
const MCP_FILE: &str = "mcp.toml";
const MEMORY_FILE: &str = "memory.toml";
const PERSONA_FILE: &str = "persona.md";
const PLUGIN_FILE: &str = "bmo-extension.toml";
const VOICE_FILE: &str = "voice.toml";

/// The flag a head's approval of each shared version is turned on by.
pub(super) const SHARE_REVIEW: &str = "personal-apps.share-review";

// One item read for a share: its name and the files of its folder.
struct Item {
  kind: String,
  name: String,
  files: BTreeMap<String, String>,
}

impl Item {
  // The folder of a bundle it is filed in: an app or an MCP server by the file it holds, whichever it was asked as.
  fn folder(&self) -> Result<(&'static str, &'static str, &'static str), Refused> {
    Ok(match self.kind.as_str() {
      SKILL => ("skills", "skills", "SKILL.md"),
      PERSONA => ("personas", "personas", PERSONA_FILE),
      VOICE => ("voices", "voices", VOICE_FILE),
      APP | MCP if self.files.contains_key(MCP_FILE) => ("mcp", "mcp_servers", MCP_FILE),
      APP | MCP => ("apps", "apps", APP_FILE),
      other => return Err(Refused::bad(format!("{other} has no folder in a plugin"))),
    })
  }
}

// A persona's front matter, as a markdown item's is read.
#[derive(Serialize)]
struct PersonaFront<'a> {
  name: &'a str,
  description: &'a str,
  #[serde(skip_serializing_if = "Option::is_none")]
  title: Option<&'a str>,
}

// A placeholder as a persona piece writes it: two opening braces, a key of lowercase ASCII letters, digits and
// hyphens joined by dots, and two closing braces.
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"\{\{([a-z0-9-]+(?:\.[a-z0-9-]+)*)\}\}").expect("the placeholder pattern compiles")
});

fn said(text: &Option<String>) -> Option<&str> {
  text.as_deref().map(str::trim).filter(|text| !text.is_empty())
}

// A persona as its bundle holds it: its words under a front matter naming it, described by its title, else its
// name, where no description is given. Words still holding a placeholder would reach another person unfilled.
fn persona_file(part: &CataloguePartRef) -> Result<String, Refused> {
  let name = part.name.as_str();
  let text = said(&part.text)
    .ok_or_else(|| Refused::bad(format!("the persona {name} is shared with its words, in text")))?;
  let unfilled: BTreeSet<&str> = PLACEHOLDER
    .captures_iter(text)
    .filter_map(|found| found.get(1))
    .map(|key| key.as_str())
    .collect();

  if !unfilled.is_empty() {
    let named: Vec<String> = unfilled.iter().map(|key| format!("{{{{{key}}}}}")).collect();

    return Err(Refused::bad(format!(
      "the persona {name} still holds {}: write the words that stand there",
      named.join(", ")
    )));
  }

  let title = said(&part.title);
  let front = PersonaFront {
    name,
    description: said(&part.description).or(title).unwrap_or(name),
    title,
  };
  let front = serde_norway::to_string(&front)
    .map_err(|why| Refused::bad(format!("the persona {name} was not written: {why}")))?;

  Ok(format!("---\n{front}---\n{text}\n"))
}

// The items the ask names, each checked: one item of the plugin's own name where it names none.
fn asked_parts(asked: &CatalogueShare, name: &str) -> Result<Vec<CataloguePartRef>, Refused> {
  let parts = if asked.parts.is_empty() {
    let kind = asked.kind.as_deref().map(str::trim).filter(|kind| !kind.is_empty()).unwrap_or(APP);

    vec![CataloguePartRef {
      kind: kind.to_owned(),
      name: name.to_owned(),
      ..CataloguePartRef::default()
    }]
  } else {
    asked.parts.clone()
  };
  let mut seen = BTreeSet::new();

  for part in &parts {
    let (kind, name) = (part.kind.as_str(), part.name.as_str());

    match kind {
      APP | MCP if app_name(name) => {}
      SKILL | VOICE if skill_name(name) => {}
      PERSONA if skill_name(name) => {
        persona_file(part)?;
      }
      APP | MCP | SKILL | PERSONA | VOICE => {
        return Err(Refused::bad(format!("{name:?} is no {kind}'s name")));
      }
      other => {
        return Err(Refused::bad(format!("{other} is no kind: app, skill, mcp, persona or voice")));
      }
    }

    // Apps and MCP servers stand in one folder of the person's PC, so they share their names.
    let group = if kind == MCP { APP } else { kind };

    if !seen.insert((group, name)) {
      return Err(Refused::bad(format!("{name:?} is named twice")));
    }
  }

  Ok(parts)
}

// Refuses an item that is a copy installed from a plugin: what somebody else shared is not the person's to share.
fn own(records: &[Record], account: &str, part: &CataloguePartRef) -> Result<(), Refused> {
  // A persona is shared as the words handed in and a voice as one of the person's own, neither a copy's.
  if ![APP, MCP, SKILL].contains(&part.kind.as_str()) {
    return Ok(());
  }

  let skill = part.kind == SKILL;
  let held = records.iter().find(|record| {
    record
      .installs
      .get(account)
      .and_then(|copy| record.versions.iter().find(|one| one.version == copy.version))
      .is_some_and(|version| {
        version
          .parts
          .iter()
          .any(|one| one.name == part.name && (if skill { one.kind == SKILL } else { on_pc(one) }))
      })
  });

  match held {
    Some(record) => Err(Refused::forbidden(format!(
      "{} is a copy installed from {}, which is not the person's to share",
      part.name, record.id
    ))),
    None => Ok(()),
  }
}

async fn read(shop: &Shop, account: &str, part: &CataloguePartRef) -> Result<Item, Refused> {
  let files = if part.kind == PERSONA {
    BTreeMap::from([(PERSONA_FILE.to_owned(), persona_file(part)?)])
  } else {
    // A voice's item is written under the words it is shared with.
    let asked = if part.kind == VOICE {
      OwnItemQuery {
        title: said(&part.title).map(str::to_owned),
        description: said(&part.description).map(str::to_owned),
      }
    } else {
      OwnItemQuery::default()
    };

    shop.receiver()?.own_item(account, &part.kind, &part.name, &asked).await?.files
  };

  Ok(Item {
    kind: part.kind.clone(),
    name: part.name.clone(),
    files,
  })
}

// A record's text as a manifest writes it, each locale somebody wrote; none where it holds none.
fn written(kept: &Record, by_locale: &BTreeMap<String, String>, one: &str) -> Option<toml::Value> {
  let said: toml::Table = by_locale
    .iter()
    .filter(|(locale, _)| !kept.machine.contains(*locale))
    .map(|(locale, text)| (locale.clone(), text.as_str().into()))
    .collect();

  if said.is_empty() {
    (!one.trim().is_empty()).then(|| one.into())
  } else {
    Some(said.into())
  }
}

// What the items' own manifests carry into the plugin's: the publisher of the item bearing the plugin's name and
// every dependency and pack member named.
#[derive(Default)]
struct Carried {
  publisher: Option<toml::Value>,
  needed: BTreeMap<&'static str, Vec<toml::Value>>,
}

impl Carried {
  fn take(&mut self, manifest: &str, inside: &str, named: bool) -> Result<(), Refused> {
    let manifest: toml::Table = manifest
      .parse()
      .map_err(|why| Refused::bad(format!("{inside}/{PLUGIN_FILE} does not read: {why}")))?;

    if named {
      self.publisher = manifest.get("publisher").cloned();
    }

    for key in ["dependencies", "pack"] {
      for one in manifest.get(key).and_then(toml::Value::as_array).into_iter().flatten() {
        let held = self.needed.entry(key).or_default();

        if !held.contains(one) {
          held.push(one.clone());
        }
      }
    }

    Ok(())
  }
}

// The items as a plugin's bundle: each in its own folder under a manifest naming them, their one memory pack at the
// root, and carried into that manifest the dependencies their own manifests name, the publisher of the item bearing
// the plugin's name and the texts the plugin already stands under.
fn filed(name: &str, items: Vec<Item>, kept: Option<&Record>) -> Result<BTreeMap<String, String>, Refused> {
  let mut bundle = BTreeMap::new();
  let mut contributes = toml::Table::new();
  let mut carried = Carried::default();

  for mut item in items {
    let (folder, point, file) = item.folder()?;
    let inside = format!("{folder}/{}", item.name);

    if let Some(pack) = item.files.remove(MEMORY_FILE) {
      if bundle.insert(MEMORY_FILE.to_owned(), pack).is_some() {
        return Err(Refused::bad(format!("more than one item carries a {MEMORY_FILE}")));
      }

      contributes.insert("memory_packs".to_owned(), vec![MEMORY_FILE].into());
    }

    if let Some(manifest) = item.files.get(PLUGIN_FILE) {
      carried.take(manifest, &inside, item.name == name)?;
    }

    let listed = contributes.entry(point).or_insert_with(|| toml::Value::Array(Vec::new()));

    if let toml::Value::Array(listed) = listed {
      listed.push(format!("{inside}/{file}").into());
    }

    bundle.extend(item.files.into_iter().map(|(path, text)| (format!("{inside}/{path}"), text)));
  }

  let mut manifest = toml::Table::new();

  manifest.insert("name".to_owned(), name.into());

  let texts = kept.map(|kept| {
    [
      ("display_name", written(kept, &kept.titles, &kept.title)),
      ("description", written(kept, &kept.descriptions, &kept.description)),
    ]
  });

  for (key, value) in texts.into_iter().flatten().chain([("publisher", carried.publisher)]) {
    if let Some(value) = value {
      manifest.insert(key.to_owned(), value);
    }
  }

  for (key, held) in carried.needed {
    manifest.insert(key.to_owned(), held.into());
  }

  manifest.insert("contributes".to_owned(), contributes.into());
  bundle.insert(PLUGIN_FILE.to_owned(), manifest.to_string());

  Ok(bundle)
}

// The scopes a target reaches beyond the maker's own, refused where it stands outside their company.
async fn needs(
  judge: Judge<'_>,
  asked: &mut Asked,
  maker: &Place,
  target: &Value,
) -> Result<BTreeSet<&'static str>, Refused> {
  let one = |scope: &'static str| Ok(BTreeSet::from([scope]));

  for scope in ["team", "heads", "company"] {
    if target[scope] == true {
      return one(scope);
    }
  }

  let number = |field: &str| target[field].as_i64().or_else(|| target[field].as_str()?.parse().ok());

  if let Some(person) = number("person") {
    return Ok(BTreeSet::from([person_scope(judge, asked, maker, person).await?]));
  }

  if let Some(unit) = number("unit") {
    let path = judge.unit_path(unit).await?;

    if path.first() != Some(&maker.company) {
      return Err(outside(format!("the unit {unit}")));
    }

    return one(if path.contains(&maker.home()) { "team" } else { "company" });
  }

  if let Some(group) = number("group") {
    let read = judge
      .chain()
      .read(&format!("/chain/groups/{group}"), Some(maker.person))
      .await
      .map_err(|_| Refused::unchecked())?;

    if !read.ok() {
      return Err(outside(format!("the group {group}")));
    }

    let mut all = BTreeSet::new();

    for member in read.body["members"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
      all.insert(person_scope(judge, asked, maker, member).await?);
    }

    return Ok(all);
  }

  Err(Refused::bad(format!(
    "{target} is no target: team, heads, company, a person, a group or a unit"
  )))
}

fn outside(what: String) -> Refused {
  Refused::new(
    http::StatusCode::FORBIDDEN,
    "other-company",
    format!("{what} stands outside the person's company"),
  )
}

async fn person_scope(
  judge: Judge<'_>,
  asked: &mut Asked,
  maker: &Place,
  person: i64,
) -> Result<&'static str, Refused> {
  let theirs = judge.place(person).await.map_err(|_| outside(format!("the person {person}")))?;

  if theirs.company != maker.company {
    return Err(outside(format!("the person {person}")));
  }

  if theirs.home() == maker.home() {
    return Ok("team");
  }

  Ok(if asked.heads(judge, person, maker.home()).await { "heads" } else { "company" })
}

// The targets asked, the team and the heads where none is named, refused where one reaches beyond the ceiling.
async fn targets(judge: Judge<'_>, maker: &Place, asked: &[Value]) -> Result<Vec<Value>, Refused> {
  let targets: Vec<Value> = if asked.is_empty() {
    ["team", "heads"].iter().map(|scope| json!({ *scope: true })).collect()
  } else {
    asked.to_vec()
  };
  let mut judged = Asked::default();

  for target in &targets {
    for scope in needs(judge, &mut judged, maker, target).await? {
      if !maker.ceiling.iter().any(|one| one == scope) {
        return Err(Refused::new(
          http::StatusCode::FORBIDDEN,
          "scope-withheld",
          format!("The person's organisation does not let them share with {scope}"),
        ));
      }
    }
  }

  Ok(targets)
}

/// A listing edit as the catalogue holds it to a listing's rules.
pub(super) fn listing_edit(edit: &CatalogueListingEdit) -> Result<ListingEdit, Refused> {
  let text = serde_json::to_string(edit).map_err(|why| Refused::failed(why.to_string()))?;

  ListingEdit::read(&text).map_err(Refused::picture)
}

// What a share asks, read whole before anything is judged.
struct Asking<'a> {
  name: &'a str,
  language: &'a str,
  parts: Vec<CataloguePartRef>,
  listing: Option<ListingEdit>,
}

fn asking(asked: &CatalogueShare) -> Result<Asking<'_>, Refused> {
  let name = asked.name.trim();
  let language = asked
    .language
    .as_deref()
    .map(str::trim)
    .filter(|language| !language.is_empty())
    .unwrap_or(FALLBACK_LANGUAGE);
  let parts = asked_parts(asked, name)?;

  if !LOCALES.contains(&language) {
    return Err(Refused::bad(format!("{language} is no language: ko, en, ja or zh-CN")));
  }

  let listing = asked.listing.as_ref().map(listing_edit).transpose()?;

  Ok(Asking {
    name,
    language,
    parts,
    listing,
  })
}

// The items' files as the plugin's bundle holds them.
async fn bundle(
  shop: &Shop,
  records: &[Record],
  account: &str,
  asked: &Asking<'_>,
) -> Result<Bundle, Refused> {
  let mut items = Vec::new();

  for part in &asked.parts {
    own(records, account, part)?;
    items.push(read(shop, account, part).await?);
  }

  let id = format!("{account}-{}", asked.name);
  let kept = records.iter().find(|record| record.id == id);
  let foldered = kept
    .and_then(|record| record.versions.last())
    .is_some_and(|version| version.parts.iter().any(|part| !part.path.is_empty()));
  let files = match items.as_mut_slice() {
    // A plugin already filed in folders stays so, its items keeping their places from version to version.
    [only] if only.name == asked.name && !foldered => std::mem::take(&mut only.files),
    _ => filed(asked.name, items, kept)?,
  };

  Ok(Bundle {
    files,
    pictures: None,
  })
}

/// What a version is kept from, beside its maker.
pub(super) struct Filing {
  pub version: String,
  pub language: String,
  pub targets: Vec<Value>,
  pub bundle: Bundle,
  pub listing: Option<ListingEdit>,
  /// The name of the repository the bundle came from, which names a plugin that names none itself.
  pub repository_name: Option<String>,
}

/// The maker's version kept in the catalogue, its settings declared on the chain.
pub(super) async fn kept(shop: &Shop, maker: &Place, filing: Filing) -> Result<Record, Refused> {
  let judge = shop.judge()?;
  let review_required = Asked::default().flag(judge, maker.person, SHARE_REVIEW, false).await;
  let chain = judge.relations().clone();
  let catalogue = shop.catalogue(&Reader::Person(maker.clone()))?;
  let (account, unit) = (maker.person.to_string(), maker.home().to_string());

  view::blocking(move || {
    let asked = Share {
      maker: &account,
      unit: &unit,
      version: &filing.version,
      targets: Value::Array(filing.targets),
      bundle: filing.bundle,
      review_required,
      language: Some(&filing.language),
      repository_name: filing.repository_name.as_deref(),
      listing: filing.listing,
    };

    super::share(&catalogue, &chain, &asked, &mut Vec::new()).map_err(Refused::picture)
  })
  .await
}

/// A version's name no other share of the plugin takes: the moment it is shared and a few random digits.
pub(super) fn fresh_version() -> String {
  format!("{}-{:06x}", crate::records::now_ms(), rand::random::<u32>() & 0x00ff_ffff)
}

// The app offered to its maker's company alone: the platform's rule naming the company, written in the maker's
// name. The account service takes that one rule from the host where the maker does not write the platform, and
// refuses it for an app recalled there.
pub(super) async fn offer_to_company(judge: Judge<'_>, key: &str, maker: &Place) -> Result<(), Refused> {
  let rules = json!([{ "who": format!("unit:{}", maker.company), "value": true }]);
  let written = judge
    .chain()
    .write_rules(&format!("app.{key}.offered"), "platform", maker.person, rules)
    .await
    .map_err(|_| Refused::unchecked())?;

  match written.status {
    status if (200..300).contains(&status) => Ok(()),
    403 => Err(Refused::forbidden(format!(
      "the account service lets nobody offer {key} in this person's name"
    ))),
    409 => Err(Refused::new(
      http::StatusCode::CONFLICT,
      "recalled",
      format!("the app {key} was recalled: an administrator alone offers it again"),
    )),
    _ => Err(Refused::unchecked()),
  }
}

/// A plugin of the maker's items shared with the targets named: judged against their ceiling, each item read with its
/// source from the receiver, a persona's words from the ask, kept under the maker's language, `en` where none is
/// named, and reviewed after. One item of the plugin's own name is the bundle itself; anything else is filed in
/// folders under a manifest.
pub async fn share(shop: &Shop, reader: &Reader, asked: &CatalogueShare) -> Result<CatalogueApp, Refused> {
  let Reader::Person(maker) = reader else {
    return Err(Refused::forbidden("the administrator shares no personal app"));
  };
  let asked_for = asking(asked)?;
  let judge = shop.judge()?;

  judge.may_make(maker.person).await?;

  let targets = targets(judge, maker, &asked.targets).await?;
  let records = {
    let catalogue = shop.catalogue(reader)?;

    view::blocking(move || Ok(catalogue.list())).await?
  };
  let account = reader.account();
  let bundle = bundle(shop, &records, &account, &asked_for).await?;
  let filing = Filing {
    version: fresh_version(),
    language: asked_for.language.to_owned(),
    targets,
    bundle,
    listing: asked_for.listing,
    repository_name: None,
  };
  let record = kept(shop, maker, filing).await?;
  let company = maker.company.to_string();
  let version = record.versions.last().map(|one| one.version.clone()).unwrap_or_default();

  owners::file_owners(judge, shop.data_root(), &company, std::slice::from_ref(&record)).await;
  offer_to_company(judge, &record.key, maker).await?;
  review::spawn_review(shop, maker.company, account, record.id.clone(), version, None);
  keep::spawn_keep(shop, record.installs.keys().cloned().collect());
  view::entry(judge, shop.data_root(), reader, &record.id).await
}
