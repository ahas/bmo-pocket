//! What the host asks the account service in console mode (docs/mcp-host.md, 「Tokens」): whether the unit
//! behind a key holds a relation on one of the host's objects, which relations a session's person holds
//! where the issuer's file says nothing, and the host's own declaration, its `relations.toml`. In
//! standalone mode no account service stands and nothing is asked: the host judges as it did before there
//! was a console.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bmo_chain::{Designed, opens_to_anyone, read_designed};
use bmo_tool::{Kept, Reach, Session, Withheld};

use crate::catalogue::judge::Judge;
use crate::catalogue::owners;
use crate::catalogue::succession::Sweep;
use crate::chain::{
  CAPABILITY_RELATION, Chain, Held, NAMESPACE, Unwritten, capability_object, capability_subject,
};
use crate::external::{REGISTRATION, Registration};
use crate::handler::Host;
use crate::owed::{Pace, Row, Rows, Settled};
use crate::placed::{Catalogue, PlacedTool};
use crate::platform_mode::PlatformMode;

/// The host's own declaration, compiled in: the relations its design holds and why.
pub const RELATIONS: &str = include_str!("../../relations.toml");

/// The object the control socket and the console face stand on: viewer reads, editor writes, and a removal
/// of what an account or a company kept asks admin of the person it is made for.
pub const HOST: &str = "pocket/host:root";

/// The object a key that issues records of slots alone holds `editor` on.
pub const SLOT_RECORDS: &str = "pocket/slot:*";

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
  /// The key is some unit's, and that unit does not hold it.
  Refused,
  /// The key is no unit's.
  Unknown,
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
  /// The rows the catalogue names that the account service has not taken yet.
  rows: Rows,
  pace: Pace,
}

impl Account {
  /// The account service as the data root's platform mode reaches it.
  pub fn of(data_root: &Path) -> Self {
    Self::reaching(Chain::of(data_root))
  }

  /// The account service as this chain reaches it: none in standalone mode.
  pub fn reaching(chain: Chain) -> Self {
    Self::paced(chain, Pace::default())
  }

  /// The same, writing the rows it owes at this pace.
  pub fn paced(chain: Chain, pace: Pace) -> Self {
    if chain.mode == PlatformMode::Standalone {
      return Self::default();
    }

    let designed = read_designed(RELATIONS).unwrap_or_else(|why| {
      eprintln!("mcp-host: {why}, so the host declares none and opens nothing to anyone");
      Vec::new()
    });
    let callers = bmo_chain::Chain::new(&chain.address, &chain.token, NAMESPACE, Duration::from_secs(10))
      .keyed(chain.key.clone());

    Self {
      judging: Some(Arc::new(Judging {
        chain,
        callers,
        designed,
        rows: Rows::default(),
        pace,
      })),
    }
  }

  /// The account service as this unit asks it: the chain under its own key, and the relations; none where nothing
  /// judges.
  pub(crate) fn chains(&self) -> Option<(&bmo_chain::Chain, &Chain)> {
    self.judging.as_ref().map(|judging| (&judging.callers, &judging.chain))
  }

  /// Whether the account service judges here: console mode.
  pub fn judges(&self) -> bool {
    self.judging.is_some()
  }

  /// How many rows the host owes the account service now.
  pub fn owes(&self) -> usize {
    self.judging.as_ref().map_or(0, |judging| judging.rows.owed().len())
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
        Some(_) => Admission::Refused,
        None => Admission::Unknown,
      },
      Err(why) => Admission::Unchecked(why),
    })
  }

  /// The relations the host declares, declared as soon as the account service answers, in a task of its own that
  /// never blocks the start; a refusal is said once, and the declaration stops there. Beside it a second task keeps
  /// the rows the catalogue names written (`keep_rows`).
  pub fn declare(&self, data_root: &Path, host: Arc<Host>) {
    let Some(judging) = self.judging.clone() else {
      return;
    };
    let data_root = data_root.to_owned();

    tokio::spawn(self.clone().keep_rows(host));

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
      }

      // Each on its own, so one another unit still declares holds no other back; it is asked again next start.
      for kind in crate::catalogue::settings::kinds() {
        if let Err(why) = judging.callers.declare(std::slice::from_ref(&kind)).await {
          eprintln!("mcp-host: {why}");
        }
      }
    });
  }

  /// The rows of what is placed written, for as long as the host runs: each tool's service, and each external
  /// server's, a member of the capabilities it names, which a call of it is asked for (`unheld`), and each owner of
  /// personal tools the owner of them. A row is owed as the catalogue first names it, whether the put that placed
  /// it wrote it or not, since a put runs in a process of its own and cannot tell the host. A row the account
  /// service did not take for want of an answer is written again after a pause that doubles to a bound; one it
  /// refused is said once and dropped.
  async fn keep_rows(self, host: Arc<Host>) {
    let Some(judging) = self.judging.clone() else {
      return;
    };
    let mut seen: Option<Arc<Catalogue>> = None;
    let mut pause = judging.pace.first;
    let data_root = host.placed.registry.as_ref().and_then(|registry| registry.data_root());
    let mut sweep = data_root.map(|data_root| (data_root, Sweep::default()));

    while !host.drain.is_stopping() {
      if self.sweep_turn(&judging, &mut sweep).await {
        sweep = None;
      }

      let catalogue = host.placed.current();

      if !seen.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, &catalogue)) {
        judging.rows.owe(rows_of(&host, &catalogue));
        seen = Some(catalogue);
      }

      pause = if self.write_owed().await && sweep.is_none() {
        judging.pace.first
      } else {
        judging.pace.after_failure(pause)
      };
      tokio::time::sleep(pause).await;
    }
  }

  // One turn at the apps whose owner stands no longer, and the rows of the catalogues' owners owed, but for those not
  // judged yet. True where nothing is left to judge.
  async fn sweep_turn(&self, judging: &Judging, sweep: &mut Option<(&Path, Sweep)>) -> bool {
    let (Some((data_root, sweep)), Ok(judge)) = (sweep, Judge::of(self)) else {
      return true;
    };
    let unjudged = sweep.turn(judge, data_root).await;
    let left_out: BTreeSet<String> = unjudged.iter().filter_map(|owner| subject_of(owner)).collect();
    let rows = owners::rows(data_root);

    judging.rows.owe(rows.into_iter().filter(|(subject, _, _)| !left_out.contains(subject)));
    unjudged.is_empty()
  }

  /// Every row owed written once: true where none is owed after it. A row the account service did not answer for
  /// stays owed, and one it refused is dropped.
  async fn write_owed(&self) -> bool {
    let Some(judging) = &self.judging else {
      return true;
    };
    let mut done = true;

    for row in judging.rows.owed() {
      let (subject, relation, object) = &row;

      match judging.chain.write((subject, relation, object)).await {
        Ok(_) => judging.rows.settle(&row, Settled::Written),
        Err(Unwritten::Later(why)) => {
          done = false;

          if judging.rows.first_failure(&row) {
            eprintln!("mcp-host: the relation {subject} {relation} {object} is not written yet: {why}");
          }
        }
        Err(Unwritten::Refused(why)) => {
          eprintln!("mcp-host: the relation {subject} {relation} {object} is dropped: {why}");
          judging.rows.settle(&row, Settled::Dropped);
        }
      }
    }

    done
  }

  /// Why a call of this tool, needing these capabilities, is refused where the account service judges: its service is
  /// no member of one of them (`pocket/capability:<capability>`, the row a put of the tool wrote), or the account
  /// service did not answer, so nothing is held. None where every one is held, where no account service judges, and
  /// for a personal tool, whose owner holds it as their own and which writes no such row.
  pub async fn unheld(&self, tool: &PlacedTool, capabilities: &[String]) -> Option<String> {
    self.judge_unheld(tool, capabilities).await.unwrap_or_else(Some)
  }

  /// `unheld` with its two refusals apart: `Ok` as the account service answered, `Err` why it did not.
  pub async fn judge_unheld(
    &self,
    tool: &PlacedTool,
    capabilities: &[String],
  ) -> Result<Option<String>, String> {
    let Some(judging) = &self.judging else {
      return Ok(None);
    };

    if tool.owner.is_some() {
      return Ok(None);
    }

    let subject = capability_subject(tool.service.as_deref());

    for capability in capabilities.iter().collect::<BTreeSet<_>>() {
      let object = capability_object(capability);
      let held = judging.chain.holds(&subject, CAPABILITY_RELATION, &object).await;

      if held != Ok(true) && self.written_now(&subject, &object).await {
        continue;
      }

      match held {
        Ok(true) => {}
        Ok(false) => return Ok(Some(format!("{subject} holds no {CAPABILITY_RELATION} of {object}"))),
        Err(why) => {
          return Err(format!(
            "whether {subject} holds {CAPABILITY_RELATION} of {object} is not judged: {why}"
          ));
        }
      }
    }

    Ok(None)
  }

  // Whether the row of a capability, owed, is written right now, before the call it would let through is refused:
  // every row owed is written once, and the call is let through where this row stands written by it.
  async fn written_now(&self, subject: &str, object: &str) -> bool {
    let Some(judging) = &self.judging else {
      return false;
    };
    let row: Row = (subject.to_owned(), CAPABILITY_RELATION.to_owned(), object.to_owned());

    if !judging.rows.is_owed(&row) {
      return false;
    }

    self.write_owed().await;
    judging.rows.is_written(&row)
  }

  /// The judgement of the session's person renewed from the account service: the apps they reach and whether they
  /// hold their personal tools, kept beside the record. A session naming no account is no person's, and holds
  /// neither. Where the account service does not answer the judgement is dropped, so nothing the person might not
  /// hold is kept. Where no account service
  /// judges nothing is asked. False where it did not answer.
  pub async fn renew(&self, session: &Session) -> bool {
    let Some(judging) = &self.judging else {
      return true;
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

    let answered = judged.is_some();

    *standing.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = judged;
    answered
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

// The rows the catalogue names, which the host writes: every placed tool's service a member of each capability its
// entries, bundles and resources name, but a personal tool's; the same for every external server registered whose
// tools are not listed yet, which the catalogue does not hold until its server answers; and each owner of personal
// tools their owner.
fn rows_of(host: &Host, catalogue: &Catalogue) -> Vec<Row> {
  let mut capabilities: Vec<(Option<String>, BTreeSet<String>)> = catalogue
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
        capabilities.push((pointer.service.clone(), registration.capabilities.into_iter().collect()));
      }
    }
  }

  let mut rows: Vec<Row> = capabilities
    .into_iter()
    .flat_map(|(service, capabilities)| {
      let member = capability_subject(service.as_deref());

      capabilities.into_iter().map(move |capability| {
        (member.clone(), CAPABILITY_RELATION.to_owned(), capability_object(&capability))
      })
    })
    .collect();

  rows.extend(catalogue.personal.keys().filter_map(|owner| {
    subject_of(owner).map(|person| (person, OWNS.to_owned(), format!("{NAMESPACE}/personal:{owner}")))
  }));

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
