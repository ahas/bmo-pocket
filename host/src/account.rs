//! What the host asks the account service in console mode (docs/api.md, 「Relations」): whether the unit behind a key
//! holds a relation on one of the host's objects, which relations a session's person holds where the issuer's file
//! says nothing, and the host's own declaration, its `relations.toml`. In standalone mode no account service stands
//! and nothing is asked: the host judges as it did before there was a console.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bmo_chain::{Designed, opens_to_anyone, read_designed};
use bmo_tool::{Kept, Reach, Session, Withheld};

use crate::chain::{CAPABILITY_RELATION, Chain, Held, NAMESPACE, capability_object, capability_subject};
use crate::external::{REGISTRATION, Registration};
use crate::handler::Host;
use crate::placed::{Catalogue, PlacedTool};
use crate::platform_mode::PlatformMode;

/// The host's own declaration, compiled in: the relations its design holds and why.
pub const RELATIONS: &str = include_str!("../../relations.toml");

/// The object the control socket and the console face stand on: viewer reads, editor writes, admin removes.
pub const HOST: &str = "pocket/host:root";

/// The object the shared catalogue's anonymous reads stand on.
pub const TOOLBOOK: &str = "pocket/toolbook:shared";

/// The kind a person's apps are, and the kind and the object a person's own personal tools stand on.
const APP_KIND: &str = "pocket/app";

/// The relation the account service is asked of a person for each: every app they reach, their own tools.
const REACHES: &str = "viewer";
const OWNS: &str = "owner";

/// How long a declaration waits before it asks again where the account service did not answer.
pub const PAUSE: Duration = Duration::from_secs(5);

/// What the account service said of a key and the relation it asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
  /// The key's unit holds it, and this is the unit.
  Held(String),
  /// The key is no unit's, or its unit does not hold it.
  Refused,
  /// The account service did not answer, so nothing is held.
  Unchecked(String),
}

/// What a session's person holds, as the account service last answered.
#[derive(Clone, Debug)]
struct Judged {
  /// Whether the person holds their own personal tools.
  personal: bool,
  /// The apps the person may reach.
  apps: Held,
}

/// The judgement kept beside a session's record while it stands, renewed at each request the record is served.
#[derive(Default)]
struct Standing(Mutex<Option<Judged>>);

impl Kept for Standing {}

/// How the host judges: not at all in standalone mode, or by the account service in console mode.
#[derive(Clone, Default)]
pub struct Account {
  judging: Option<Arc<Judging>>,
}

struct Judging {
  chain: Chain,
  callers: bmo_chain::Chain,
  designed: Vec<Designed>,
}

impl Account {
  /// The account service as the data root's platform mode reaches it.
  pub fn of(data_root: &Path) -> Self {
    Self::reaching(Chain::of(data_root))
  }

  /// The account service as this chain reaches it: none in standalone mode.
  pub fn reaching(chain: Chain) -> Self {
    if chain.mode == PlatformMode::Standalone {
      return Self::default();
    }

    let designed = read_designed(RELATIONS).unwrap_or_else(|why| {
      eprintln!("mcp-host: {why}, so the host declares none and opens nothing to anyone");
      Vec::new()
    });
    let callers = bmo_chain::Chain::new(&chain.address, &chain.token, NAMESPACE, Duration::from_secs(10));

    Self {
      judging: Some(Arc::new(Judging {
        chain,
        callers,
        designed,
      })),
    }
  }

  /// Whether the account service judges here: console mode.
  pub fn judges(&self) -> bool {
    self.judging.is_some()
  }

  /// The account service as the registry's verbs reach it, or the one that stands for none.
  pub fn chain(&self) -> Option<&Chain> {
    self.judging.as_ref().map(|judging| &judging.chain)
  }

  /// Whether the host's own lines hand `relation` on `object` to everyone, so it is opened with no one asked. In
  /// standalone mode, where nothing judges, a read the host opened is open.
  pub fn opens_to_anyone(&self, relation: &str, object: &str) -> bool {
    self
      .judging
      .as_ref()
      .is_none_or(|judging| opens_to_anyone(&judging.designed, relation, object))
  }

  /// What the account service says of the unit behind `key`: whether it holds `relation` on `object`, and, where
  /// `person` is named (`user:<id>`), whether it acts for them and they hold it. None where no account service
  /// judges, so the old tokens alone stand.
  pub async fn admit(
    &self,
    key: &str,
    relation: &str,
    object: &str,
    person: Option<&str>,
  ) -> Option<Admission> {
    let judging = self.judging.as_ref()?;

    Some(match judging.callers.check_caller(key, relation, object, person).await {
      Ok(verdict) => match verdict.caller {
        Some(caller) if verdict.holds => Admission::Held(caller),
        _ => Admission::Refused,
      },
      Err(why) => Admission::Unchecked(why),
    })
  }

  /// The relations the host declares, declared as soon as the account service answers, in a task of its own that
  /// never blocks the start; a refusal is said once, and the declaration stops there. Once they stand, the rows of
  /// what is registered already are written: each tool's service, and each external server's, a member of the
  /// capabilities it names, which a call of it is asked for (`unheld`), and each owner of personal tools the owner
  /// of them.
  pub fn declare(&self, data_root: &Path, host: Arc<Host>) {
    let Some(judging) = self.judging.clone() else {
      return;
    };
    let data_root = data_root.to_owned();

    tokio::spawn(async move {
      let key = match bmo_chain::identity_key(&data_root, NAMESPACE) {
        Ok(key) => key,
        Err(why) => {
          eprintln!("mcp-host: the relations are not declared: {why}");
          return;
        }
      };

      if let Err(why) = judging.callers.declare_when_answered(&key, &judging.designed, PAUSE).await {
        eprintln!("mcp-host: {why}");
        return;
      }

      let catalogue = host.placed.current();

      for (service, capabilities) in registered_capabilities(&host, &catalogue) {
        for line in
          crate::install::capability_relations(&judging.chain, service.as_deref(), &capabilities).await
        {
          if line.contains("is not on the account service") {
            eprintln!("mcp-host: {line}");
          }
        }
      }

      for owner in catalogue.personal.keys() {
        let Some(person) = subject_of(owner) else {
          continue;
        };
        let object = format!("{NAMESPACE}/personal:{owner}");

        if let Err(why) = judging.chain.relate("PUT", (&person, "owner", &object)).await {
          eprintln!("mcp-host: {why}");
        }
      }
    });
  }

  /// Why a call of this tool, needing these capabilities, is refused where the account service judges: its service is
  /// no member of one of them (`pocket/capability:<capability>`, the row a put of the tool wrote), or the account
  /// service did not answer, so nothing is held. None where every one is held, where no account service judges, and
  /// for a personal tool, whose owner holds it as their own and which writes no such row.
  pub async fn unheld(&self, tool: &PlacedTool, capabilities: &[String]) -> Option<String> {
    let judging = self.judging.as_ref()?;

    if tool.owner.is_some() {
      return None;
    }

    let subject = capability_subject(tool.service.as_deref());

    for capability in capabilities.iter().collect::<BTreeSet<_>>() {
      let object = capability_object(capability);

      match judging.chain.holds(&subject, CAPABILITY_RELATION, &object).await {
        Ok(true) => {}
        Ok(false) => return Some(format!("{subject} holds no {CAPABILITY_RELATION} of {object}")),
        Err(why) => {
          return Some(format!(
            "whether {subject} holds {CAPABILITY_RELATION} of {object} is not judged: {why}"
          ));
        }
      }
    }

    None
  }

  /// The judgement of the session's person renewed from the account service: the apps they reach and whether they
  /// hold their personal tools, kept beside the record. A session naming no account is no person's, and holds
  /// neither. Where the account service does not answer the judgement is dropped, so nothing the person might not
  /// hold is kept. Where no account service judges nothing is asked.
  pub async fn renew(&self, session: &Session) {
    let Some(judging) = &self.judging else {
      return;
    };
    let standing = session.kept.get_or_keep(Standing::default);
    let judged = match person(session) {
      None => Some(Judged {
        personal: false,
        apps: Held::Only(BTreeSet::new()),
      }),
      Some((account, subject)) => {
        let personal =
          judging.chain.holds(&subject, OWNS, &format!("{NAMESPACE}/personal:{account}")).await;
        // The apps are the account service's to say only where the record's own file does not say them.
        let apps = if session.withheld_apps_file.is_some() {
          Ok(Held::Every)
        } else {
          judging.chain.held_of(&subject, REACHES, APP_KIND).await
        };

        match (personal, apps) {
          (Ok(personal), Ok(apps)) => Some(Judged { personal, apps }),
          (personal, apps) => {
            let why = personal.err().or(apps.err()).unwrap_or_default();

            eprintln!("mcp-host: the standing of the account {account} is not judged: {why}");
            None
          }
        }
      }
    };

    *standing.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = judged;
  }

  /// Renews the judgement only where the record has none yet.
  pub async fn ensure(&self, session: &Session) {
    if self.judges() && self.judged(session).is_none() {
      self.renew(session).await;
    }
  }

  fn judged(&self, session: &Session) -> Option<Judged> {
    let standing = session.kept.get_or_keep(Standing::default);
    let held = standing.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

    held.clone()
  }

  /// The apps a session whose record names no file does not reach: none in standalone mode; otherwise every app but
  /// those its person holds a relation on, every app where none is judged.
  pub fn withheld(&self, session: &Session) -> Withheld {
    if !self.judges() {
      return Withheld::default();
    }

    match self.judged(session).map(|judged| judged.apps) {
      Some(Held::Every) => Withheld::default(),
      Some(Held::Only(reached)) => Withheld::Except(reached),
      None => Withheld::Every,
    }
  }

  /// Whether the session holds the personal tools of the account its record names: that account's own name in
  /// standalone mode, and in console mode only where the person holds them as their own.
  pub fn holds_personal(&self, session: &Session) -> bool {
    if !self.judges() {
      return session.owner_account.is_some();
    }

    self.judged(session).is_some_and(|judged| judged.personal)
  }

  /// What a session whose record names no file lets its person's personal tools reach: the network and the secrets in
  /// standalone mode and where the person holds their own tools, neither otherwise.
  pub fn personal_reach(&self, session: &Session) -> Reach {
    let reaches = !self.judges() || self.judged(session).is_some_and(|judged| judged.personal);

    Reach {
      network: reaches,
      secrets: reaches,
    }
  }
}

// The capabilities each service's tools name, for the rows the host writes at its start: every placed tool but a
// personal one, and every external server registered whose tools are not listed yet, which the catalogue does not
// hold until its server answers.
fn registered_capabilities(host: &Host, catalogue: &Catalogue) -> Vec<(Option<String>, BTreeSet<String>)> {
  let mut rows: Vec<(Option<String>, BTreeSet<String>)> = catalogue
    .tools
    .iter()
    .map(|tool| (tool.service.clone(), crate::install::asks(&tool.manifest).0))
    .collect();
  let served: BTreeSet<&str> = catalogue.tools.iter().map(|tool| tool.folder.as_str()).collect();

  if let Some(registry) = &host.placed.registry {
    for pointer in registry.entries().0 {
      if pointer.owner.is_some() || served.contains(pointer.name.as_str()) {
        continue;
      }

      if pointer.dir.join(REGISTRATION).exists()
        && let Ok(registration) = Registration::read(&pointer.dir)
      {
        rows.push((pointer.service.clone(), registration.capabilities.into_iter().collect()));
      }
    }
  }

  rows
}

// The account a session's record names, and the subject the account service knows them by: a person is a user by
// number alone.
fn person(session: &Session) -> Option<(String, String)> {
  let account = session.owner_account.as_ref()?;

  subject_of(account).map(|subject| (account.clone(), subject))
}

/// The subject of the person a session acts for, as the account service names them.
pub fn subject_of(account: &str) -> Option<String> {
  account.parse::<i32>().ok().map(|id| format!("user:{id}"))
}
