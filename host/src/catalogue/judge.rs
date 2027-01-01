//! Who reads a catalogue and from where in the chain, every judgement asked of the account service at each call
//! (docs/catalogue.md, 「Who sees what」).

use std::collections::BTreeMap;

use serde_json::Value;

use super::refused::Refused;
use crate::account::{Account, subject_of};
use crate::chain::{Chain, NAMESPACE};

/// The kind of the setting of whom a person may share with.
const SCOPE: &str = "personal-apps.share-scope";

/// The flag a person makes personal apps of their own by.
const MAKE: &str = "personal-apps.make";

/// The targets a person shares with where the chain names none.
const DEFAULT_TARGETS: [&str; 2] = ["team", "heads"];

/// The account service as the catalogue asks it.
#[derive(Clone, Copy)]
pub struct Judge<'a> {
  chain: &'a bmo_chain::Chain,
  relations: &'a Chain,
}

/// Where a person stands: their company, the units from it down to their home unit, and the targets their chain
/// lets them share with.
#[derive(Clone, Debug)]
pub struct Place {
  pub person: i64,
  pub company: i64,
  pub units: Vec<i64>,
  pub ceiling: Vec<String>,
}

/// Who reads a catalogue: a person of the company, or the administrator, naming the company, and a member of it as
/// well where it is the company their home unit stands in.
#[derive(Clone, Debug)]
pub enum Reader {
  Person(Place),
  Administrator {
    account: i64,
    company: i64,
    member: Option<Place>,
  },
}

impl Reader {
  /// Where the reader stands as a member of the company read: none for the administrator reading another.
  pub fn member(&self) -> Option<&Place> {
    match self {
      Self::Person(place) => Some(place),
      Self::Administrator { member, .. } => member.as_ref(),
    }
  }

  pub fn company(&self) -> i64 {
    match self {
      Self::Person(place) => place.company,
      Self::Administrator { company, .. } => *company,
    }
  }

  pub fn person(&self) -> i64 {
    match self {
      Self::Person(place) => place.person,
      Self::Administrator { account, .. } => *account,
    }
  }

  /// The account key the reader's copies and seen mark are kept under.
  pub fn account(&self) -> String {
    self.person().to_string()
  }

  pub fn administers(&self) -> bool {
    matches!(self, Self::Administrator { .. })
  }
}

fn units_in(path: &[String]) -> Vec<i64> {
  path.iter().filter_map(|link| link.strip_prefix("unit:")?.parse().ok()).collect()
}

impl Place {
  /// The unit the person stands in: the company where no unit is below it.
  pub fn home(&self) -> i64 {
    self.units.last().copied().unwrap_or(self.company)
  }
}

impl<'a> Judge<'a> {
  /// The account service of the host, unchecked where none judges: a catalogue is a company's.
  pub fn of(account: &'a Account) -> Result<Self, Refused> {
    account
      .chains()
      .map(|(chain, relations)| Self { chain, relations })
      .ok_or_else(Refused::unchecked)
  }

  pub fn relations(&self) -> &'a Chain {
    self.relations
  }

  pub fn chain(&self) -> &'a bmo_chain::Chain {
    self.chain
  }

  async fn holds(&self, subject: &str, relation: &str, object: &str) -> Result<bool, Refused> {
    self.relations.holds(subject, relation, object).await.map_err(|why| {
      eprintln!("catalogue: {why}");
      Refused::unchecked()
    })
  }

  /// Refused `no-receiver` where the account service does not yet let this host act for the person or read the
  /// account model: an older one refuses such a call, which would read as a right the person lacks.
  pub async fn ready(&self, person: i64) -> Result<(), Refused> {
    let unit = format!("service:{NAMESPACE}");
    let acts = self.holds(&unit, "act_for", &format!("web/user:{person}")).await?;
    let reads = self.holds(&unit, "viewer", "web/account-model:root").await?;

    if acts && reads {
      return Ok(());
    }

    Err(Refused::no_receiver("The account service does not yet let this host act for people"))
  }

  pub async fn is_admin(&self, person: i64) -> Result<bool, Refused> {
    self.holds(&format!("user:{person}"), "admin", "platform:root").await
  }

  /// Where the person stands, as their chain's path for the share scope names it.
  pub async fn place(&self, person: i64) -> Result<Place, Refused> {
    let answer = match self.chain.resolve(SCOPE, bmo_chain::Subject::Person(person)).await {
      Ok(bmo_chain::Resolution::Resolved(answer)) => answer,
      Ok(_) => return Err(Refused::unchecked()),
      Err(why) => {
        eprintln!("catalogue: {SCOPE} was not resolved for person {person}: {why}");
        return Err(Refused::unchecked());
      }
    };
    let units = units_in(&bmo_chain::path_of(&answer));
    let company = *units.first().ok_or_else(|| {
      Refused::new(
        http::StatusCode::FORBIDDEN,
        "other-company",
        format!("the person {person} stands outside the person's company"),
      )
    })?;
    let ceiling = answer["value"]
      .as_array()
      .map(|keys| keys.iter().filter_map(Value::as_str).map(str::to_owned).collect())
      .unwrap_or_else(|| DEFAULT_TARGETS.iter().map(|key| (*key).to_owned()).collect());

    Ok(Place {
      person,
      company,
      units,
      ceiling,
    })
  }

  /// The setting `key` as the chain resolves it for the person, none where no link names a value; refused where
  /// the chain does not answer.
  pub async fn resolved(&self, person: i64, key: &str) -> Result<Option<Value>, Refused> {
    match self.chain.resolve(key, bmo_chain::Subject::Person(person)).await {
      Ok(bmo_chain::Resolution::Resolved(answer)) => Ok(Some(answer)),
      Ok(_) => Ok(None),
      Err(why) => {
        eprintln!("catalogue: {key} was not resolved for person {person}: {why}");
        Err(Refused::unchecked())
      }
    }
  }

  /// Refused where the person's organisation does not let them make personal apps of their own.
  pub async fn may_make(&self, person: i64) -> Result<(), Refused> {
    let answer = self.resolved(person, MAKE).await?;

    if bmo_chain::flag(answer.as_ref(), true) {
      return Ok(());
    }

    Err(Refused::new(
      http::StatusCode::FORBIDDEN,
      "personal-apps-withheld",
      "The person's organisation does not let them make personal apps",
    ))
  }

  /// The units from the company down to `unit`.
  pub async fn unit_path(&self, unit: i64) -> Result<Vec<i64>, Refused> {
    let answer = match self.chain.resolve(SCOPE, bmo_chain::Subject::Unit(unit)).await {
      Ok(bmo_chain::Resolution::Resolved(answer)) => answer,
      Ok(_) => return Err(Refused::not_found(format!("no unit {unit} stands"))),
      Err(why) => {
        eprintln!("catalogue: the path of unit {unit} was not read: {why}");
        return Err(Refused::unchecked());
      }
    };

    Ok(units_in(&bmo_chain::path_of(&answer)))
  }

  /// The reader an account names: a platform administrator for the company asked, else the person where they stand.
  pub async fn reader(&self, account: &str, company: Option<i64>) -> Result<Reader, Refused> {
    let person: i64 = subject_of(account)
      .and_then(|_| account.parse().ok())
      .ok_or_else(|| Refused::bad(format!("{account:?} is no account")))?;

    self.ready(person).await?;

    if !self.is_admin(person).await? {
      return self.place(person).await.map(Reader::Person);
    }

    // A company named is read, and none named reads as an empty one.
    let company = company.unwrap_or(0);
    let member = match company {
      0 => None,
      _ => self.place(person).await.ok().filter(|place| place.company == company),
    };

    Ok(Reader::Administrator {
      account: person,
      company,
      member,
    })
  }
}

// What a reader's judgement asks of the chain more than once in one reading, kept for that reading alone.
#[derive(Default)]
pub(super) struct Asked {
  heads: BTreeMap<(i64, i64), bool>,
  groups: BTreeMap<String, bool>,
  flags: BTreeMap<String, Result<Option<Value>, ()>>,
}

impl Asked {
  // Whether the person heads the unit, as the chain answers a unit's link to its writers alone.
  pub(super) async fn heads(&mut self, judge: Judge<'_>, person: i64, unit: i64) -> bool {
    if let Some(known) = self.heads.get(&(person, unit)) {
      return *known;
    }

    let read = judge.chain.entry(SCOPE, &format!("unit:{unit}"), person).await;
    let heads = read.is_ok_and(|read| read.ok() && read.body["writable"].as_bool().unwrap_or(false));

    self.heads.insert((person, unit), heads);
    heads
  }

  // Whether the person is one of the group's members, as the chain answers the group to its company.
  pub(super) async fn in_group(&mut self, judge: Judge<'_>, person: i64, group: &str) -> bool {
    if let Some(known) = self.groups.get(group) {
      return *known;
    }

    let read = judge.chain.read(&format!("/chain/groups/{group}"), Some(person)).await;
    let member = read.is_ok_and(|read| {
      read.ok()
        && read.body["members"]
          .as_array()
          .is_some_and(|members| members.iter().any(|one| one.as_i64() == Some(person)))
    });

    self.groups.insert(group.to_owned(), member);
    member
  }

  // A flag resolved for the person, `fallback` where the chain says nothing; a chain that does not answer allows
  // nothing, whatever the fallback.
  pub(super) async fn flag(&mut self, judge: Judge<'_>, person: i64, key: &str, fallback: bool) -> bool {
    self.checked(judge, person, key, fallback).await.unwrap_or(false)
  }

  // The flag as `flag` reads it, a chain that does not answer said apart from one that says no.
  pub(super) async fn checked(
    &mut self,
    judge: Judge<'_>,
    person: i64,
    key: &str,
    fallback: bool,
  ) -> Result<bool, Refused> {
    if !self.flags.contains_key(key) {
      let answer = match judge.chain.resolve(key, bmo_chain::Subject::Person(person)).await {
        Ok(bmo_chain::Resolution::Resolved(answer)) => Ok(Some(answer)),
        Ok(_) => Ok(None),
        Err(why) => {
          eprintln!("catalogue: {key} was not resolved for person {person}: {why}");
          Err(())
        }
      };

      self.flags.insert(key.to_owned(), answer);
    }

    self.flags[key]
      .as_ref()
      .map(|answer| bmo_chain::flag(answer.as_ref(), fallback))
      .map_err(|()| Refused::unchecked())
  }
}
