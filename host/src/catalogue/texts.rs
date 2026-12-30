//! An item's text in each language, and its listing (docs/catalogue.md, 「Text in several languages」).

use bmo_pocket_client::catalogue::{CatalogueApp, CatalogueListingEdit, TranslationRunRequest};

use super::judge::Reader;
use super::refused::Refused;
use super::shop::Shop;
use super::view;
use super::{FALLBACK_LANGUAGE, LocaleText, Record, owners, publish};

/// The locales an item's text is written in, each with the language's name a translation is asked in.
const LANGUAGES: [(&str, &str); 4] =
  [("ko", "Korean"), ("en", "English"), ("ja", "Japanese"), ("zh-CN", "Simplified Chinese")];

// One locale's text written on the record, marked as a translation's where `machine` says so; the locale cleared
// where no title is given.
async fn write_text(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  locale: &str,
  text: Option<(String, String, Option<String>)>,
  machine: bool,
) -> Result<(), Refused> {
  let catalogue = shop.catalogue(reader)?;
  let (id, locale) = (id.to_owned(), locale.to_owned());

  view::blocking(move || {
    let text = text.as_ref().map(|(title, description, details)| LocaleText {
      title,
      description,
      details: details.as_deref(),
    });

    super::set_text(&catalogue, &id, &locale, text, machine)
      .map_err(Refused::app)
      .map(|_| ())
  })
  .await
}

/// One locale's text set by the plugin's owner, its machine mark taken away; the locale cleared where no title and
/// no description are given.
pub async fn text(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  locale: &str,
  title: Option<&str>,
  description: Option<&str>,
) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;

  view::seen_app(judge, shop.data_root(), reader, id).await?;

  if !LANGUAGES.iter().any(|(one, _)| *one == locale) {
    return Err(Refused::bad(format!("{locale} is no locale: ko, en, ja or zh-CN")));
  }

  owners::may_edit(judge, reader, id).await?;

  let text = match (title, description) {
    (None, None) => None,
    (title, description) => {
      Some((title.unwrap_or_default().to_owned(), description.unwrap_or_default().to_owned(), None))
    }
  };

  write_text(shop, reader, id, locale, text, false).await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

/// What a publisher sets of a plugin's listing written on the record, with no new version.
pub async fn set_listing(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  edit: &CatalogueListingEdit,
) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;

  view::seen_app(judge, shop.data_root(), reader, id).await?;
  owners::may_edit(judge, reader, id).await?;

  let edit = publish::listing_edit(edit)?;
  let catalogue = shop.catalogue(reader)?;
  let app = id.to_owned();

  view::blocking(move || {
    super::set_listing(&catalogue, &app, &edit, &mut Vec::new())
      .map_err(Refused::picture)
      .map(|_| ())
  })
  .await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

// One locale's missing text filled from the maker's, the long description with it where the record holds one.
async fn filled(
  shop: &Shop,
  account: &str,
  record: &Record,
  (locale, language): (&str, &str),
) -> Result<Option<(String, String, Option<String>)>, Refused> {
  let own = record.language.as_deref().unwrap_or(FALLBACK_LANGUAGE);
  let long = record.listing.details.get(own);
  let held = record.titles.get(locale);
  let details_missing = long.is_some() && !record.listing.details.contains_key(locale);

  if record.language.as_deref() == Some(locale)
    || (held.is_some() && !(record.machine.contains(locale) && details_missing))
  {
    return Ok(None);
  }

  let receiver = shop.receiver()?;
  let translated = |text: &str| {
    let asked = TranslationRunRequest {
      purpose: "document".to_owned(),
      language: language.to_owned(),
      text: text.to_owned(),
    };
    let receiver = receiver.clone();
    let account = account.to_owned();

    async move { receiver.translation_run(&account, &asked).await.map(|run| run.text.trim().to_owned()) }
  };
  let (title, description) = match held {
    Some(title) => (title.clone(), record.descriptions.get(locale).cloned().unwrap_or_default()),
    None => (translated(&record.title).await?, translated(&record.description).await?),
  };
  let details = match long.filter(|_| details_missing) {
    Some(long) => Some(translated(long).await?),
    None => None,
  };

  Ok(Some((title, description, details)))
}

/// Each locale of the four the item holds no title in filled by the receiver's translation of the maker's title,
/// description and long description, and written with the machine mark; a locale whose translation fails is left
/// out.
pub async fn translate(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  if !view.may.translate {
    return Err(Refused::forbidden(format!("the languages of {id} are not the person's to fill")));
  }

  // A locale's text holds a title and a description, so a plugin with no one-line description has nothing to fill.
  if !record.description.trim().is_empty() {
    let account = reader.account();

    for (locale, language) in LANGUAGES {
      match filled(shop, &account, &record, (locale, language)).await {
        Ok(Some(text)) => write_text(shop, reader, id, locale, Some(text), true).await?,
        Ok(None) => {}
        Err(why) => eprintln!("catalogue: {id} was not translated into {language}: {}", why.message),
      }
    }
  }

  view::entry(judge, shop.data_root(), reader, id).await
}
