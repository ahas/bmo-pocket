//! Who an item reaches: its link, the units it is switched on for, recall, withdrawal, approval and promotion
//! (docs/catalogue.md, 「Who an item reaches」).

use std::collections::BTreeSet;

use bmo_pocket_client::catalogue::CatalogueApp;
use http::StatusCode;
use serde_json::{Value, json};

use super::judge::{Asked, Judge, Reader};
use super::refused::Refused;
use super::shop::Shop;
use super::view::{self, headed_links, setting};
use super::{Catalogue, builtins_view, keep};

fn conflict(code: &'static str, why: String) -> Refused {
  Refused::new(StatusCode::CONFLICT, code, why)
}

// A link the reader writes at: one the listing names for them.
async fn link_of(judge: Judge<'_>, reader: &Reader, unit: Option<i64>) -> Result<String, Refused> {
  let mut asked = Asked::default();
  let headed = headed_links(judge, &mut asked, reader).await;
  let link = match (reader, unit) {
    (Reader::Administrator { .. }, None) => "platform".to_owned(),
    (_, Some(unit)) => format!("unit:{unit}"),
    (Reader::Person(_), None) => return Err(Refused::bad("a head names the unit")),
  };

  if headed.contains(&link) || reader.administers() {
    Ok(link)
  } else {
    Err(Refused::forbidden(format!("the person heads no {link} of theirs")))
  }
}

// A link's value and delegation written in the reader's name.
async fn write_link(
  judge: Judge<'_>,
  reader: &Reader,
  key: &str,
  link: &str,
  value: Value,
  delegation: &str,
) -> Result<(), Refused> {
  let judged = |status: u16| match status {
    status if (200..300).contains(&status) => Ok(()),
    409 => Err(conflict("locked", format!("a link above {link} holds the setting {key}"))),
    403 => Err(Refused::forbidden(format!("the person does not write {link}"))),
    _ => Err(Refused::unchecked()),
  };
  let written = judge
    .chain()
    .write_value(key, link, reader.person(), value)
    .await
    .map_err(|_| Refused::unchecked())?;

  judged(written.status)?;

  let delegated = judge
    .chain()
    .write_delegation(key, link, reader.person(), delegation)
    .await
    .map_err(|_| Refused::unchecked())?;

  judged(delegated.status)
}

// The people standing under a unit, as its subtree answers its head.
async fn members_under(judge: Judge<'_>, unit: i64, head: i64) -> Vec<String> {
  let Ok(read) = judge.chain().read(&format!("/units/{unit}/subtree"), Some(head)).await else {
    return Vec::new();
  };
  let mut people = BTreeSet::new();

  for one in read.body["units"].as_array().into_iter().flatten() {
    for member in one["members"].as_array().into_iter().flatten() {
      if member["left"] != true
        && let Some(user) = member["user"].as_i64()
      {
        people.insert(user.to_string());
      }
    }

    for head in one["heads"].as_array().into_iter().flatten() {
      if let Some(user) = head["user"].as_i64() {
        people.insert(user.to_string());
      }
    }
  }

  people.into_iter().collect()
}

/// The app turned on or off for a unit the reader heads, locked below where they ask; each member's copy is kept
/// after.
pub async fn switch_unit(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  unit: i64,
  on: bool,
  lock: bool,
) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;
  let link = link_of(judge, reader, Some(unit)).await?;

  if on && record.withdrawn.is_some() {
    return Err(conflict("withdrawn", format!("the app {id} was withdrawn")));
  }

  if on && view.approval.required && !view.approval.approved {
    return Err(conflict(
      "awaiting-approval",
      format!("the newest version of {id} waits for a head's approval"),
    ));
  }

  if on {
    write_link(judge, reader, &setting(&record, "offered"), &link, Value::Null, "inherit").await?;
  }

  let delegation = if lock { "lock" } else { "inherit" };

  write_link(judge, reader, &setting(&record, "on"), &link, Value::Bool(on), delegation).await?;
  keep::spawn_keep(shop, members_under(judge, unit, reader.person()).await);
  view::entry(judge, shop.data_root(), reader, id).await
}

/// The app recalled at a unit the reader heads, or at the platform for the administrator: its `offered` off and
/// locked there, and each copy under it taken away as it is kept.
pub async fn recall(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  unit: Option<i64>,
) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;
  let link = link_of(judge, reader, unit).await?;
  let offered = setting(&record, "offered");

  write_link(judge, reader, &offered, &link, Value::Bool(false), "lock").await?;

  // At the platform, the rule offering it to its company goes too, since a rule stands over its link's own word.
  if link == "platform" {
    let answered = judge
      .chain()
      .write_rules(&offered, "platform", reader.person(), json!([]))
      .await
      .map_err(|_| Refused::unchecked())?;

    match answered.status {
      status if (200..300).contains(&status) => {}
      403 => return Err(Refused::forbidden(format!("the person does not write {link}"))),
      _ => return Err(Refused::unchecked()),
    }
  }

  let people = match unit {
    Some(unit) => members_under(judge, unit, reader.person()).await,
    None => record.installs.keys().cloned().collect(),
  };

  keep::spawn_keep(shop, people);
  Ok(view::entry(judge, shop.data_root(), reader, id).await.unwrap_or(view))
}

// One change of the record, off the runtime's threads.
async fn changed(
  shop: &Shop,
  reader: &Reader,
  change: impl FnOnce(&Catalogue) -> Result<(), String> + Send + 'static,
) -> Result<(), Refused> {
  let catalogue = shop.catalogue(reader)?;

  view::blocking(move || change(&catalogue).map_err(Refused::app)).await
}

/// The app withdrawn by its owner, its maker or the administrator.
pub async fn withdraw(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (_, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  if !view.may.withdraw {
    return Err(Refused::forbidden(format!("the app {id} is not the person's to withdraw")));
  }

  let app = id.to_owned();

  changed(shop, reader, move |catalogue| super::withdraw(catalogue, &app).map(|_| ())).await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

/// A version approved by a head of the maker's home unit.
pub async fn approve(
  shop: &Shop,
  reader: &Reader,
  id: &str,
  version: &str,
) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  if !view.may.approve || !record.versions.iter().any(|one| one.version == version) {
    return Err(Refused::forbidden(format!(
      "the version {version} of {id} is not the person's to approve"
    )));
  }

  let (app, version, by) = (id.to_owned(), version.to_owned(), reader.account());

  changed(shop, reader, move |catalogue| {
    super::approve(catalogue, &app, &version, &by).map(|_| ())
  })
  .await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

/// The request to make the app a platform app.
pub async fn promote(shop: &Shop, reader: &Reader, id: &str, note: &str) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (_, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  if !view.may.promote {
    return Err(Refused::forbidden(format!("the app {id} is not the person's to put forward")));
  }

  let (app, by, note) = (id.to_owned(), reader.account(), note.to_owned());

  changed(shop, reader, move |catalogue| super::promote(catalogue, &app, &by, &note).map(|_| ())).await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

/// A built-in switched off or on for the reader themselves, or for a unit they head: the app's own setting on the
/// chain, which gates its screens and the tools that stand under its key.
pub async fn switch_builtin(
  shop: &Shop,
  reader: &Reader,
  name: &str,
  unit: Option<i64>,
  on: bool,
) -> Result<CatalogueApp, Refused> {
  let Some(place) = reader.member() else {
    return Err(Refused::forbidden("the administrator switches no built-in extension of a company"));
  };
  let judge = shop.judge()?;
  let link = match unit {
    Some(unit) => link_of(judge, reader, Some(unit)).await?,
    None => format!("person:{}", place.person),
  };
  let delegation = if unit.is_some() { "inherit" } else { "raise" };

  write_link(judge, reader, &format!("app.{name}.on"), &link, Value::Bool(on), delegation).await?;

  let mut asked = Asked::default();
  let headed = headed_links(judge, &mut asked, reader).await;

  builtins_view::builtins(judge, shop.data_root(), &mut asked, reader, &headed)
    .await?
    .into_iter()
    .find(|one| one.name == name)
    .ok_or_else(|| Refused::not_found(format!("the store holds no built-in extension {name}")))
}
