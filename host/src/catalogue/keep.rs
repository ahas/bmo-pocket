//! Each person's copies kept to what the chain and the catalogue say (docs/catalogue.md, 「Keeping the copies」).

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

use serde_json::Value;

use super::judge::{Asked, Judge};
use super::refused::Refused;
use super::shop::Shop;
use super::view::{self, INSTALL, PERSONA, VOICE, approved, grows, setting};
use super::{Catalogue, Record, copies};

// One keeping of an account's copies at a time: a keeping asked while one runs waits for it, then keeps again.
static KEEPING: LazyLock<Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>> =
  LazyLock::new(Default::default);

/// The accounts' copies kept in the background; what fails is logged, since nobody waits on it.
pub fn spawn_keep(shop: &Shop, accounts: Vec<String>) {
  for account in accounts {
    let shop = shop.clone();

    tokio::spawn(async move {
      if let Err(why) = keep(&shop, &account).await {
        eprintln!("catalogue: the copies of account {account} were not kept: {}", why.message);
      }
    });
  }
}

/// The person's copies kept to what the chain and the catalogue say: a copy no longer offered taken away, one on an
/// older version moved where the newest asks for nothing more, and one a unit turned on for them installed where
/// they hold none. What the receiver refuses, a PC not heard among it, stays as it is until the next keeping.
pub async fn keep(shop: &Shop, account: &str) -> Result<(), Refused> {
  let held = KEEPING
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .entry(account.to_owned())
    .or_default()
    .clone();
  let _held = held.lock().await;

  keep_now(shop, account).await
}

async fn records(catalogue: &Catalogue) -> Result<Vec<Record>, Refused> {
  let catalogue = catalogue.clone();

  view::blocking(move || Ok(catalogue.list())).await
}

// What one account's keeping stands on.
struct Keeping<'a> {
  shop: &'a Shop,
  judge: Judge<'a>,
  catalogue: Catalogue,
  account: &'a str,
  person: i64,
  may_install: bool,
}

impl Keeping<'_> {
  async fn one(&self, record: &Record) -> Result<(), Refused> {
    let Some(latest) = record.versions.last() else {
      return Ok(());
    };
    let copy = record.installs.get(self.account);
    // A copy is taken away only on the chain's word that the app is no longer offered, never on its silence.
    let offered = self.judge.resolved(self.person, &setting(record, "offered")).await?;
    let offered = bmo_chain::flag(offered.as_ref(), true);
    let (shop, catalogue, account) = (self.shop, &self.catalogue, self.account);

    match copy {
      Some(_) if !offered => copies::drop_copy(shop, catalogue, account, &record.id).await,
      Some(copy) if copy.version != latest.version && approved(latest) => {
        let from = record.versions.iter().find(|one| one.version == copy.version);

        if from.is_none_or(|from| grows(from, latest)) {
          return Ok(());
        }

        let seen = Some(copy.version.as_str());

        copies::install_version(shop, catalogue, account, &record.id, &latest.version, &copy.how, seen)
          .await
      }
      Some(_) => Ok(()),
      None if offered && self.may_install && record.withdrawn.is_none() && approved(latest) => {
        let on = self.judge.resolved(self.person, &setting(record, "on")).await?;
        let by_unit = on.as_ref().is_some_and(|on| {
          on["value"] == Value::Bool(true)
            && on["from"].as_str().is_some_and(|from| from.starts_with("unit:"))
        });

        if by_unit {
          copies::install_version(shop, catalogue, account, &record.id, &latest.version, "unit", None).await
        } else {
          Ok(())
        }
      }
      None => Ok(()),
    }
  }
}

// Whether the plugin holds anything a holder's brain or voices stand for: a lesson, a persona or a voice.
fn holds_content(record: &Record) -> bool {
  record.versions.iter().any(|version| {
    !version.memories.is_empty()
      || version.parts.iter().any(|part| [PERSONA, VOICE].contains(&part.kind.as_str()))
  })
}

async fn keep_now(shop: &Shop, account: &str) -> Result<(), Refused> {
  let person: i64 =
    account.parse().map_err(|_| Refused::bad(format!("{account} is no person's account")))?;
  let judge = shop.judge()?;
  let company = judge.place(person).await?.company;
  let catalogue = Catalogue::of(shop.data_root(), &company.to_string()).map_err(Refused::bad)?;
  let may_install = Asked::default().flag(judge, person, INSTALL, true).await;
  let keeping = Keeping {
    shop,
    judge,
    catalogue,
    account,
    person,
    may_install,
  };

  for record in records(&keeping.catalogue).await? {
    if let Err(why) = keeping.one(&record).await {
      eprintln!("catalogue: {account}'s copy of {} was not kept: {}", record.id, why.message);
    }
  }

  // The copies as they now stand decide whose brains and voices hold each item's content.
  for record in records(&keeping.catalogue).await?.iter().filter(|record| holds_content(record)) {
    copies::settle(shop, &keeping.catalogue, account, &record.id).await;
  }

  Ok(())
}
