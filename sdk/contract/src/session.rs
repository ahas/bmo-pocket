//! The session record a call is made under, issued with its token on the control socket (docs/api.md, 「The
//! session record」).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One grant a session holds: a resource it may act on, an opaque name its issuer and its tools agree on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Granted {
  pub resource: String,
}

/// One session's record, as the host keeps it and hands it to every call. Its field names are camel case on the
/// wire. A field the record does not know is refused rather than dropped, so an issuer that hands something new is
/// told rather than ignored.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
  /// Who holds the session, a name a tool may read and the host never interprets.
  pub holder_name: String,
  /// The namespaces the session may use.
  pub namespaces: BTreeSet<String>,
  /// What the session may be shown, by the names the manifests declare, as the issuer resolved them.
  pub capabilities: BTreeSet<String>,
  /// The resources the session may act on.
  pub grants: Vec<Granted>,
  /// The full names of the entries its namespaces list by name, as the issuer resolved them; every other entry
  /// the session holds stands in its toolbook.
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub shown: BTreeSet<String>,
  /// The full names of the only entries the session reaches, those for the system alone among them; every entry
  /// its namespaces and capabilities give it where none. The host alone checks it, so a tool is handed the record
  /// without it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub entries: Option<BTreeSet<String>>,
  /// The slots whose filling entries the session holds, besides those of its namespaces. The host alone reads it,
  /// so a tool is handed the record without it.
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub slots: BTreeSet<String>,
  /// Variables handed to every call's environment.
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub variables: BTreeMap<String, String>,
  /// A file holding a JSON object of strings, read afresh at every call and laid over `variables`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub variables_file: Option<PathBuf>,
  /// A file naming the apps the session does not reach, read afresh at every listing, description and call. The
  /// host alone checks it, so a tool is handed the record without it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub withheld_apps_file: Option<PathBuf>,
  /// The account the session acts for, as its issuer judged it: the owner whose personal tools it holds, and no
  /// other owner's (docs/mcp-host.md, 「Personal tools」).
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub owner_account: Option<String>,
  /// Where its owner's personal tools run, which a call of one is relayed to. The host alone reads it, so a tool is
  /// handed the record without it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub runner: Option<Runner>,
  /// The folder its owner's secrets stand in, one file a secret, which a call of a personal tool naming secrets is
  /// handed from (docs/mcp-host.md, 「Personal tools」). The host alone reads it, so a tool is handed the record
  /// without it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub secret_space: Option<PathBuf>,
  /// The issuer's own metadata, handed to every call and never read by the host.
  #[serde(default, skip_serializing_if = "Map::is_empty")]
  pub labels: Map<String, Value>,
  /// When the session lapses, in epoch milliseconds; none stands until it is revoked.
  #[serde(default)]
  pub expires_at: Option<u64>,
  /// When it was issued, in epoch milliseconds.
  #[serde(default)]
  pub created_at: u64,
  /// What the session's tools keep for it while its record stands, ended when the record goes; never written
  /// down.
  #[serde(skip)]
  pub kept: crate::kept::Keeping,
}

impl Session {
  /// Whether the session holds every capability of these names.
  pub fn holds<S: AsRef<str>>(&self, wanted: &[S]) -> bool {
    wanted.iter().all(|one| self.capabilities.contains(one.as_ref()))
  }

  /// Whether the session may use this namespace.
  pub fn uses(&self, namespace: &str) -> bool {
    self.namespaces.contains(namespace)
  }

  /// Whether the session's grants hold this resource, compared whole.
  pub fn granted(&self, resource: &str) -> bool {
    self.grants.iter().any(|grant| grant.resource == resource)
  }

  /// Whether the session's `entries` lets it reach the entry of this full name: any, where it names none.
  pub fn reaches(&self, full: &str) -> bool {
    self.entries.as_ref().is_none_or(|entries| entries.contains(full))
  }

  /// Whether the session has lapsed at `now`, in epoch milliseconds.
  pub fn lapsed(&self, now: u64) -> bool {
    self.expires_at.is_some_and(|expires| expires <= now)
  }

  /// The variables its `variablesFile` holds, read afresh: none where it names no file, and why where the file
  /// does not stand or does not read as an object of strings.
  pub fn file_variables(&self) -> Result<BTreeMap<String, String>, String> {
    let Some(file) = &self.variables_file else {
      return Ok(BTreeMap::new());
    };
    let text = std::fs::read_to_string(file)
      .map_err(|why| format!("its variables file {}: {why}", file.display()))?;

    serde_json::from_str(&text)
      .map_err(|why| format!("its variables file {} is no object of strings: {why}", file.display()))
  }

  /// The apps the session does not reach, read afresh from its `withheldAppsFile`: none said where it names no file,
  /// which the host's reader judges by the relations the session's person holds, and why where the file does not
  /// stand or does not read as `{"apps": [<key>…]}`, which its reader takes as every app withheld.
  pub fn withheld_apps(&self) -> Result<Option<Withheld>, String> {
    Ok(self.withheld_file()?.map(|read| Withheld::Some(read.apps)))
  }

  /// What its owner's personal tools may reach beyond their own folders, read afresh from its `withheldAppsFile`:
  /// the file's `personal`, neither where it says nothing of them; none said where it names no file, which the
  /// host's reader judges by the relations the session's person holds; why where the file does not stand or does
  /// not read, which its reader takes as neither.
  pub fn personal_reach(&self) -> Result<Option<Reach>, String> {
    Ok(self.withheld_file()?.map(|read| read.personal))
  }

  // Its `withheldAppsFile` read afresh: none where it names no file, and why where the file does not stand or does
  // not read.
  fn withheld_file(&self) -> Result<Option<WithheldFile>, String> {
    let Some(file) = &self.withheld_apps_file else {
      return Ok(None);
    };
    let text = std::fs::read_to_string(file)
      .map_err(|why| format!("its withheld-apps file {}: {why}", file.display()))?;

    serde_json::from_str(&text)
      .map(Some)
      .map_err(|why| format!("its withheld-apps file {} does not read: {why}", file.display()))
  }
}

/// What a session's owner's personal tools may reach beyond their own folders, as the issuer judged it for the
/// person: the network, at the addresses a tool's manifest names, and the secrets it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reach {
  #[serde(default)]
  pub network: bool,
  #[serde(default)]
  pub secrets: bool,
}

/// The apps a session does not reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Withheld {
  /// Those named.
  Some(BTreeSet<String>),
  /// Every app: its file did not read.
  Every,
  /// Every app but those named: the apps a person holds a relation on.
  Except(BTreeSet<String>),
}

impl Default for Withheld {
  fn default() -> Self {
    Self::Some(BTreeSet::new())
  }
}

impl Withheld {
  /// Whether the app of this key is withheld.
  pub fn holds(&self, app: &str) -> bool {
    match self {
      Self::Some(apps) => apps.contains(app),
      Self::Every => true,
      Self::Except(reached) => !reached.contains(app),
    }
  }
}

/// Where a session's owner's personal tools run (docs/api.md, 「The runner」): a socket the passage is asked on, or a
/// command started for each call that speaks it on its standard input and output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Runner {
  /// A socket each call is relayed over, a connection of its own.
  Socket(PathBuf),
  /// A command as words, started for each call.
  Command(Vec<String>),
}

/// A withheld-apps file as its issuer writes it: its `apps`, and its `personal`, what the person's personal tools may
/// reach, beside whatever else the issuer keeps in it, which the host reads past.
#[derive(Deserialize)]
struct WithheldFile {
  apps: BTreeSet<String>,
  #[serde(default)]
  personal: Reach,
}

/// What an issuer asks a session to be issued with: the record less the times the host answers, and how long
/// it stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionRequest {
  pub holder_name: String,
  #[serde(default)]
  pub namespaces: BTreeSet<String>,
  #[serde(default)]
  pub capabilities: BTreeSet<String>,
  #[serde(default)]
  pub grants: Vec<Granted>,
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub shown: BTreeSet<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub entries: Option<BTreeSet<String>>,
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub slots: BTreeSet<String>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub variables: BTreeMap<String, String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub variables_file: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub withheld_apps_file: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub owner_account: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub runner: Option<Runner>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub secret_space: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Map::is_empty")]
  pub labels: Map<String, Value>,
  /// How long the session stands, in milliseconds; none stands until it is revoked.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub ttl_ms: Option<u64>,
}

impl SessionRequest {
  /// The record it asks for, issued at `now`, in epoch milliseconds.
  pub fn issued_at(self, now: u64) -> Session {
    Session {
      holder_name: self.holder_name,
      namespaces: self.namespaces,
      capabilities: self.capabilities,
      grants: self.grants,
      shown: self.shown,
      entries: self.entries,
      slots: self.slots,
      variables: self.variables,
      variables_file: self.variables_file,
      withheld_apps_file: self.withheld_apps_file,
      owner_account: self.owner_account,
      runner: self.runner,
      secret_space: self.secret_space,
      labels: self.labels,
      expires_at: self.ttl_ms.map(|ttl| now.saturating_add(ttl)),
      created_at: now,
      kept: Default::default(),
    }
  }
}
