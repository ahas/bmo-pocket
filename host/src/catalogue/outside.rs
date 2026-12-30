//! A plugin read from outside the company's catalogue, a repository's or a registry's: previewed as a share would
//! read it, kept as the installer's own item aimed at them alone, and installed for them
//! (docs/catalogue.md, 「Installing from outside」).

use bmo_pocket_client::catalogue::CatalogueApp;
use serde_json::{Value, json};

use super::judge::{Place, Reader};
use super::refused::Refused;
use super::shop::Shop;
use super::view;
use super::{Bundle, FALLBACK_LANGUAGE, LOCALES, Record, copies, keep, owners, publish};

/// The reader where they are a member of the company read, who alone install an item of it.
pub(super) fn installer(reader: &Reader) -> Result<&Place, Refused> {
  reader
    .member()
    .ok_or_else(|| Refused::forbidden("the administrator installs no item of a company"))
}

/// The language a plain text of the item is written in, `en` where none is named.
pub(super) fn language(asked: Option<&str>) -> Result<&str, Refused> {
  let language = asked.map(str::trim).filter(|one| !one.is_empty()).unwrap_or(FALLBACK_LANGUAGE);

  if LOCALES.contains(&language) {
    Ok(language)
  } else {
    Err(Refused::bad(format!("{language} is no language: {}", LOCALES.join(", "))))
  }
}

/// What a share of the bundle would say it is, nothing kept.
pub(super) async fn previewed(shop: &Shop, bundle: &Bundle, name: Option<&str>) -> Result<Value, Refused> {
  let (root, bundle, name) = (shop.data_root().to_owned(), bundle.clone(), name.map(str::to_owned));

  view::blocking(move || super::preview(&root, &bundle, name.as_deref()).map_err(Refused::picture)).await
}

/// The bundle kept in the installer's company's catalogue as their own item, aimed at them alone.
pub(super) async fn share_own(
  shop: &Shop,
  reader: &Reader,
  bundle: Bundle,
  version: &str,
  language: &str,
  repository_name: Option<&str>,
) -> Result<Record, Refused> {
  let place = installer(reader)?;
  let filing = publish::Filing {
    version: version.to_owned(),
    language: language.to_owned(),
    targets: vec![json!({ "person": place.person })],
    bundle,
    listing: None,
    repository_name: repository_name.map(str::to_owned),
  };
  let record = publish::kept(shop, place, filing).await?;
  let company = place.company.to_string();

  owners::file_owners(shop.judge()?, shop.data_root(), &company, std::slice::from_ref(&record)).await;
  Ok(record)
}

/// The item installed for the reader and their copies kept.
pub(super) async fn install(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let installed = copies::install(shop, reader, id).await?;

  keep::spawn_keep(shop, vec![reader.account()]);
  Ok(installed)
}

/// The id an item of this name takes as the reader's own.
pub(super) fn own_id(reader: &Reader, previewed: &Value) -> String {
  format!("{}-{}", reader.account(), previewed["name"].as_str().unwrap_or_default())
}

/// The key of the record where its newest version stands, not withdrawn, as these very bytes.
pub(super) fn standing_as<'a>(record: &'a Record, version: &str, source_hash: &str) -> Option<&'a str> {
  let latest = record.versions.last()?;
  let same = record.withdrawn.is_none() && latest.version == version && latest.source_hash == source_hash;

  same.then_some(record.key.as_str())
}
