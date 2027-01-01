//! A person's copies: installed, moved onto the newest version, taken away and adopted (docs/catalogue.md,
//! 「Installing one」). The receiver places and takes away the items; the record says what stands.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, Mutex};

use bmo_pocket_client::catalogue::{
  CatalogueApp, CataloguePart, CheckRequest, HeldRequest, PlaceRequest, SettleRequest,
};
use http::StatusCode;
use serde_json::Value;
use tokio::sync::OwnedMutexGuard;

use super::judge::{Asked, Judge, Reader};
use super::refused::Refused;
use super::shop::Shop;
use super::view::{self, CONTENT, INSTALL, approved, on_pc, part_wire, setting};
use super::{Catalogue, Part, Record, Version, github, registries};

// One change of an account's copy of one plugin at a time.
static HELD: LazyLock<Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>> =
  LazyLock::new(Default::default);

pub(super) async fn hold(account: &str, id: &str) -> OwnedMutexGuard<()> {
  let held = HELD
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .entry(format!("{account}/{id}"))
    .or_default()
    .clone();

  held.lock_owned().await
}

fn conflict(code: &'static str, why: String) -> Refused {
  Refused::new(StatusCode::CONFLICT, code, why)
}

fn not_installed(id: &str) -> Refused {
  Refused::new(StatusCode::NOT_FOUND, "not-installed", format!("the person holds no copy of {id}"))
}

fn latest_of(record: &Record) -> Result<&Version, Refused> {
  record
    .versions
    .last()
    .ok_or_else(|| Refused::not_found(format!("the app {} has no version", record.id)))
}

fn version_of<'a>(record: &'a Record, version: &str) -> Result<&'a Version, Refused> {
  record
    .versions
    .iter()
    .find(|one| one.version == version)
    .ok_or_else(|| Refused::not_found(format!("the app {} has no version {version}", record.id)))
}

fn wire_parts(record: &Record, parts: &[Part]) -> Result<Vec<CataloguePart>, Refused> {
  parts.iter().map(|part| part_wire(part, &record.key)).collect()
}

// Every item any version holds, each once, as the newest version holding it says it.
fn every_part(record: &Record) -> Result<Vec<CataloguePart>, Refused> {
  let mut seen = BTreeSet::new();
  let mut parts = Vec::new();

  for version in record.versions.iter().rev() {
    for part in &version.parts {
      let class = if on_pc(part) { "pc" } else { part.kind.as_str() };

      if seen.insert((class.to_owned(), part.name.clone())) {
        parts.push(part_wire(part, &record.key)?);
      }
    }
  }

  Ok(parts)
}

fn held_request(record: &Record) -> Result<HeldRequest, Refused> {
  Ok(HeldRequest {
    key: record.key.clone(),
    every: every_part(record)?,
  })
}

async fn record_now(catalogue: &Catalogue, id: &str) -> Result<Record, Refused> {
  let (catalogue, id) = (catalogue.clone(), id.to_owned());

  view::blocking(move || {
    catalogue
      .get(&id)
      .ok_or_else(|| Refused::not_found(format!("the catalogue holds no app {id}")))
  })
  .await
}

async fn record_uninstalled(catalogue: &Catalogue, id: &str, account: &str) -> Result<(), Refused> {
  let (catalogue, id, account) = (catalogue.clone(), id.to_owned(), account.to_owned());

  view::blocking(move || super::uninstall(&catalogue, &id, &account).map_err(Refused::app).map(|_| ()))
    .await
}

// The version's files as the catalogue keeps them.
async fn files_of(
  catalogue: &Catalogue,
  id: &str,
  version: &str,
) -> Result<BTreeMap<String, String>, Refused> {
  let (catalogue, id, version) = (catalogue.clone(), id.to_owned(), version.to_owned());
  let read = view::blocking(move || catalogue.source(&id, Some(&version)).map_err(Refused::app)).await?;

  serde_json::from_value(read["files"].clone())
    .map_err(|why| Refused::failed(format!("the source does not read: {why}")))
}

/// One version of a plugin placed for the account and recorded, nothing done where the copy has moved on from
/// `seen` while it was waited for.
pub(super) async fn install_version(
  shop: &Shop,
  catalogue: &Catalogue,
  account: &str,
  id: &str,
  version: &str,
  how: &str,
  seen: Option<&str>,
) -> Result<(), Refused> {
  let _held = hold(account, id).await;
  let record = record_now(catalogue, id).await?;
  let copy = record.installs.get(account).map(|copy| copy.version.as_str());

  if copy != seen {
    return Ok(());
  }

  let placing = version_of(&record, version)?;
  let asked = PlaceRequest {
    key: record.key.clone(),
    version: version.to_owned(),
    hash: placing.source_hash.clone(),
    files: files_of(catalogue, id, version).await?,
    parts: wire_parts(&record, &placing.parts)?,
    every: every_part(&record)?,
    lessons: placing.memories.iter().filter_map(|one| serde_json::to_value(one).ok()).collect(),
    first: copy.is_none(),
  };
  let receiver = shop.receiver()?;

  receiver.place(account, id, &asked).await?;

  let (kept, app, holder, version, how) =
    (catalogue.clone(), id.to_owned(), account.to_owned(), version.to_owned(), how.to_owned());
  let recorded = view::blocking(move || {
    super::install(&kept, &app, &holder, &version, &how).map_err(Refused::app).map(|_| ())
  })
  .await;

  // A first install nothing recorded leaves nothing behind.
  if recorded.is_err()
    && asked.first
    && let Err(why) = receiver.remove(account, id, &held_request(&record)?).await
  {
    eprintln!("catalogue: {id} was not taken back from {account}: {}", why.message);
  }

  recorded
}

/// The account's copy taken away from the receiver and then from the record.
pub(super) async fn drop_copy(
  shop: &Shop,
  catalogue: &Catalogue,
  account: &str,
  id: &str,
) -> Result<(), Refused> {
  let _held = hold(account, id).await;
  let record = record_now(catalogue, id).await?;

  shop.receiver()?.remove(account, id, &held_request(&record)?).await?;
  record_uninstalled(catalogue, id, account).await
}

/// The lessons and voices the receiver holds for the account set to the copy as it now stands. A failure is said
/// and asked again at the next settling.
pub(super) async fn settle(shop: &Shop, catalogue: &Catalogue, account: &str, id: &str) {
  let settled = async {
    let record = record_now(catalogue, id).await?;
    let lessons = record
      .installs
      .get(account)
      .and_then(|copy| record.versions.iter().find(|one| one.version == copy.version))
      .map(|version| version.memories.iter().filter_map(|one| serde_json::to_value(one).ok()).collect())
      .unwrap_or_default();
    let asked = SettleRequest {
      key: record.key.clone(),
      lessons,
    };

    shop.receiver()?.settle(account, id, &asked).await
  };

  if let Err(why) = settled.await {
    eprintln!("catalogue: {id} of {account} was not settled: {}", why.message);
  }
}

// The person's own word on whether the app is on for them, written in their name.
async fn write_own(judge: Judge<'_>, record: &Record, person: i64, on: bool) -> Result<(), Refused> {
  let written = judge
    .chain()
    .write_value(&setting(record, "on"), &format!("person:{person}"), person, Value::Bool(on))
    .await
    .map_err(|_| Refused::unchecked())?;

  match written.status {
    status if (200..300).contains(&status) => Ok(()),
    // A setting no longer declared holds no word of the person's to write.
    404 if written.body["code"] == "no-such-kind" => Ok(()),
    409 => Err(conflict(
      "locked",
      format!("the person's organisation keeps the app {} as it set it", record.id),
    )),
    403 => Err(Refused::forbidden(format!("the app {} is not the person's to switch", record.id))),
    _ => Err(Refused::unchecked()),
  }
}

// Refused where the organisation keeps the app on for the person, before anything of theirs is taken away.
async fn own_is_open(judge: Judge<'_>, record: &Record, person: i64) -> Result<(), Refused> {
  let link = format!("person:{person}");
  let read = judge
    .chain()
    .entry(&setting(record, "on"), &link, person)
    .await
    .map_err(|_| Refused::unchecked())?;

  if read.ok() && read.body["writable"] == false {
    return Err(conflict(
      "locked",
      format!("the person's organisation keeps the app {} on for them", record.id),
    ));
  }

  Ok(())
}

// The plugins of the company, indexed by the `publisher` and `name` a dependency names: the publisher being the
// name an item's own manifest gives it, not the account the record answers to.
async fn members(catalogue: &Catalogue) -> Result<BTreeMap<(String, String), Record>, Refused> {
  let catalogue = catalogue.clone();
  let records = view::blocking(move || Ok(catalogue.list())).await?;

  Ok(
    records
      .into_iter()
      .filter_map(|record| {
        let publisher = record.versions.last()?.extension.as_ref()?.publisher.clone()?;

        Some(((publisher, record.name.clone()), record))
      })
      .collect(),
  )
}

// What one item names it needs, each found and allowed, or why the whole is refused.
struct Needs<'a> {
  judge: Judge<'a>,
  person: i64,
  account: String,
  asked: Asked,
  resolver: BTreeMap<(String, String), Record>,
}

impl Needs<'_> {
  async fn member(&mut self, of: &Record, named: &str) -> Result<Record, Refused> {
    let missing = |why: String| conflict("dependency-missing", why);
    let Some((publisher, name)) = named.split_once('.') else {
      return Err(missing(format!(
        "the app {} names the member {named}, which is no <publisher>.<name>",
        of.id
      )));
    };
    let member = self
      .resolver
      .get(&(publisher.to_owned(), name.to_owned()))
      .ok_or_else(|| missing(format!("the app {} needs {named}, which is no item shared with you", of.id)))?
      .clone();
    let latest = member
      .versions
      .last()
      .ok_or_else(|| missing(format!("the app {} needs {named}, which has no version", of.id)))?;

    if !member.installs.contains_key(&self.account) {
      let withheld = |why: &str| {
        Refused::new(
          StatusCode::FORBIDDEN,
          "dependency-withheld",
          format!("the app {} needs {named}, {why}", of.id),
        )
      };

      if member.withdrawn.is_some() {
        return Err(withheld("which was withdrawn"));
      }

      if !approved(latest) {
        return Err(withheld("whose newest version waits for a head's approval"));
      }

      if !self.asked.flag(self.judge, self.person, &setting(&member, "offered"), true).await {
        return Err(withheld("which is not offered to you"));
      }
    }

    Ok(member)
  }

  /// Every dependency and pack member `app` stands for, and each of theirs in turn, in an order naming a needed
  /// item before the item that needs it, leaving out the ones already held.
  async fn needed(&mut self, app: &Record) -> Result<Vec<Record>, Refused> {
    // A post-order walk: `Enter` queues an item's members, `Exit` adds the item once its members are added. `open`
    // holds the path now walked, so a member leading back onto it is a cycle; `done` every item queued.
    enum Walk {
      Enter(Record),
      Exit(Record),
    }

    let mut order = Vec::new();
    let mut done = BTreeSet::new();
    let mut open = BTreeSet::new();
    let mut stack = vec![Walk::Exit(app.clone()), Walk::Enter(app.clone())];

    while let Some(walk) = stack.pop() {
      match walk {
        Walk::Exit(one) => {
          open.remove(&one.id);

          if one.id != app.id && !one.installs.contains_key(&self.account) {
            order.push(one);
          }
        }
        Walk::Enter(one) => {
          open.insert(one.id.clone());

          let Some(extension) = one.versions.last().and_then(|version| version.extension.as_ref()) else {
            continue;
          };

          for named in extension.dependencies.iter().chain(extension.pack.iter()) {
            let member = self.member(&one, named).await?;

            if open.contains(&member.id) {
              return Err(conflict(
                "dependency-cycle",
                format!("the app {} needs {named}, which leads back to an app that needs it", one.id),
              ));
            }

            if done.insert(member.id.clone()) {
              stack.push(Walk::Exit(member.clone()));
              stack.push(Walk::Enter(member));
            }
          }
        }
      }
    }

    Ok(order)
  }
}

fn member_of(reader: &Reader, what: &str) -> Result<i64, Refused> {
  reader.member().map(|place| place.person).ok_or_else(|| {
    Refused::forbidden(format!("the administrator {what} of a company they are no member of"))
  })
}

// The app and what it needs, checked whole by the receiver before anything of them is placed.
async fn place_all(
  shop: &Shop,
  catalogue: &Catalogue,
  judge: Judge<'_>,
  person: i64,
  account: &str,
  order: &[Record],
) -> Result<(), Refused> {
  let receiver = shop.receiver()?;

  for record in order {
    let asked = CheckRequest {
      key: record.key.clone(),
      parts: wire_parts(record, &latest_of(record)?.parts)?,
    };

    receiver.check(account, &record.id, &asked).await?;
  }

  for record in order {
    let version = latest_of(record)?.version.clone();

    install_version(shop, catalogue, account, &record.id, &version, "self", None).await?;
    settle(shop, catalogue, account, &record.id).await;
    write_own(judge, record, person, true).await?;
  }

  Ok(())
}

/// The plugin's newest version installed for the reader, what it needs first.
pub async fn install(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let person = member_of(reader, "installs no shared app")?;
  let judge = shop.judge()?;
  let (record, view) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  if view.installed.is_some() {
    return Ok(view);
  }

  if record.withdrawn.is_some() {
    return Err(conflict("withdrawn", format!("the app {id} was withdrawn")));
  }

  if !approved(latest_of(&record)?) {
    return Err(conflict(
      "awaiting-approval",
      format!("the newest version of {id} waits for a head's approval"),
    ));
  }

  let mut asked = Asked::default();

  if !asked.checked(judge, person, INSTALL, true).await? {
    return Err(Refused::new(
      StatusCode::FORBIDDEN,
      "install-withheld",
      "The person's organisation does not let them install apps shared with them",
    ));
  }

  if !asked.checked(judge, person, &setting(&record, "offered"), true).await? {
    return Err(Refused::new(
      StatusCode::FORBIDDEN,
      "not-offered",
      format!("the person's organisation does not offer the app {id} to them"),
    ));
  }

  let account = reader.account();
  let catalogue = shop.catalogue(reader)?;
  let mut needs = Needs {
    judge,
    person,
    account: account.clone(),
    asked,
    resolver: members(&catalogue).await?,
  };
  let mut order = needs.needed(&record).await?;

  order.push(record);
  place_all(shop, &catalogue, judge, person, &account, &order).await?;
  view::entry(judge, shop.data_root(), reader, id).await
}

/// The reader's copy moved onto the newest version.
pub async fn update(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  member_of(reader, "holds no copy")?;

  let judge = shop.judge()?;
  // A plugin that came from a repository or a registry is read there again first: what stands now is shared as a
  // new version, which the copy then moves onto as any copy does.
  let (record, _) = view::seen_app(judge, shop.data_root(), reader, id).await?;

  github::share_newest(shop, reader, &record).await?;
  registries::share_newest(shop, reader, &record).await?;

  let (record, _) = view::seen_app(judge, shop.data_root(), reader, id).await?;
  let account = reader.account();
  let copy = record.installs.get(&account).ok_or_else(|| not_installed(id))?;
  let latest = latest_of(&record)?;

  if !approved(latest) {
    return Err(conflict(
      "awaiting-approval",
      format!("the newest version of {id} waits for a head's approval"),
    ));
  }

  if copy.version != latest.version {
    let catalogue = shop.catalogue(reader)?;

    install_version(shop, &catalogue, &account, id, &latest.version, &copy.how, Some(&copy.version))
      .await?;
    settle(shop, &catalogue, &account, id).await;
  }

  view::entry(judge, shop.data_root(), reader, id).await
}

/// The reader's copy taken away, and the app turned off for them.
pub async fn uninstall(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, _) = view::seen_app(judge, shop.data_root(), reader, id).await?;
  let (person, account) = (reader.person(), reader.account());
  let catalogue = shop.catalogue(reader)?;

  if !record.installs.contains_key(&account) {
    return Err(not_installed(id));
  }

  own_is_open(judge, &record, person).await?;
  write_own(judge, &record, person, false).await?;
  drop_copy(shop, &catalogue, &account, id).await?;
  settle(shop, &catalogue, &account, id).await;
  view::let_go(judge, shop.data_root(), reader, id).await
}

/// The reader's copy made their own personal app, and no longer a copy of the plugin.
pub async fn adopt(shop: &Shop, reader: &Reader, id: &str) -> Result<CatalogueApp, Refused> {
  let judge = shop.judge()?;
  let (record, _) = view::seen_app(judge, shop.data_root(), reader, id).await?;
  let (person, account) = (reader.person(), reader.account());
  let adoptable = record
    .installs
    .get(&account)
    .and_then(|copy| record.versions.iter().find(|one| one.version == copy.version))
    .is_some_and(|version| version.parts.iter().any(|part| !CONTENT.contains(&part.kind.as_str())));

  if !adoptable {
    return Err(Refused::forbidden(format!("{id} holds nothing to adopt as one's own")));
  }

  own_is_open(judge, &record, person).await?;
  judge.may_make(person).await?;

  let catalogue = shop.catalogue(reader)?;

  {
    let _held = hold(&account, id).await;
    let record = record_now(&catalogue, id).await?;

    shop.receiver()?.adopt(&account, id, &held_request(&record)?).await?;
    write_own(judge, &record, person, false).await?;
    record_uninstalled(&catalogue, id, &account).await?;
  }

  settle(shop, &catalogue, &account, id).await;
  view::entry(judge, shop.data_root(), reader, id).await
}
