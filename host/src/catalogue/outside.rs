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

/// The bundle standing in the installer's company's catalogue as their own item `id`: as it stands where its newest
/// version is these bytes and not withdrawn, its settings declared again; else shared, aimed at them alone, under
/// `version`, or under that name and the hash where other bytes took it.
pub(super) async fn keep_own(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  bundle: Bundle,
  version: &str,
  language: &str,
  repository_name: Option<&str>,
) -> Result<Record, Refused> {
  let place = installer(reader)?;
  let hash = super::source_hash(&bundle.files);
  let mut version = version.to_owned();

  if let Some(record) = view::record_of(shop.data_root(), reader, id).await? {
    if record.withdrawn.is_none() && record.versions.last().is_some_and(|latest| latest.source_hash == hash)
    {
      return declared(shop, record).await;
    }

    if record.versions.iter().any(|one| one.version == version && one.source_hash != hash) {
      version = format!("{version}-{}", &hash[..8]);
    }
  }

  let filing = publish::Filing {
    version,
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

// The record's two settings declared on the chain, which may have let them go since it was shared.
async fn declared(shop: &Shop, record: Record) -> Result<Record, Refused> {
  let chain = shop.judge()?.relations().clone();

  view::blocking(move || {
    super::declare_settings(&chain, &record, &record.key).map_err(Refused::app)?;
    Ok(record)
  })
  .await
}

/// The name of the version of a record that stands newest.
pub(super) fn newest_version(record: &Record) -> String {
  record.versions.last().map(|one| one.version.clone()).unwrap_or_default()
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
