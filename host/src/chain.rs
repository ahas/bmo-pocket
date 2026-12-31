//! An app's two settings declared on the account service's delegation chain as its tool is put, or from its unit's
//! declaration file where the app is a screen alone (docs/api.md, 「An app on the delegation chain」): whether the
//! app is offered, which a link below only narrows, and whether it is on, which the nearest link decides and a
//! person's own link only raises. The host reads neither; a session's issuer resolves them.

use std::collections::BTreeSet;
use std::path::Path;

use bmo_tool::manifest::{AppPart, Text};
use hyper::Uri;
use serde_json::{Value, json};

use bmo_chain::CALLER_KEY;

use crate::outbound::{Call, blocking, exchange};
use crate::platform_mode::PlatformMode;

/// The unit every app's settings are declared by, so a later put of the same app declares them again.
pub const DECLARED_BY: &str = "pocket";

/// The variables naming the account service's address and its token, and the env file under the data root they
/// stand in where the environment names neither.
const ADDRESS: &str = "WEB_ADDRESS";
const TOKEN: &str = "WEB_TOKEN";
const TOKEN_FILE: &str = "WEB_TOKEN_FILE";
const ENV_FILE: &str = "env/web.env";

/// What a line said of a call standalone mode does not make opens with.
const STANDALONE: &str = "standalone, no account service stands";

/// The account service the delegation chain is kept by, as the platform mode reaches it: its base address and its
/// bearer token, each empty where nothing names it, and why the token file `WEB_TOKEN_FILE` names did not read, where
/// it did not. The default is console mode with nothing named, which refuses every call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
  pub mode: PlatformMode,
  pub address: String,
  pub token: String,
  pub token_unread: Option<String>,
  /// The key this unit calls the account service under, from the data root's `env/identity/pocket.token`; empty
  /// where none stands, which the account service answers as a call with no key.
  pub key: String,
}

/// The unit's namespace: the key it calls under and the objects it writes relations on.
pub const NAMESPACE: &str = "pocket";

/// The relation a tool's service holds on a capability: written when its tool is put, asked when its tool is called.
pub const CAPABILITY_RELATION: &str = "member";

/// The object a capability stands on, in the unit's namespace.
pub fn capability_object(capability: &str) -> String {
  format!("{NAMESPACE}/capability:{capability}")
}

/// The subject a tool's capabilities are written for and asked of: the service the tool is registered for, and the
/// host itself for a tool put by hand or a service named otherwise than the account service names one.
pub fn capability_subject(service: Option<&str>) -> String {
  let named = service.filter(|name| {
    !name.is_empty()
      && name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_')
  });

  format!("service:{}", named.unwrap_or(NAMESPACE))
}

/// The kind key of an app's setting of this name.
pub fn kind_key(app: &str, setting: &str) -> String {
  format!("app.{app}.{setting}")
}

/// The two kinds an app declares, each by its key: offered, a flag that narrows, at the platform and the units;
/// and on, a flag the nearest link decides, at the platform, the units and the person, written by the person and
/// their heads, where a person's own link raises the flag and never lowers what a link above it said
/// (`personRaises`).
pub fn kinds(app: &AppPart) -> Vec<(String, Value)> {
  let said = format!("{}: {}", app.name.one().trim(), app.description.one().trim());
  let titles = titles(app);
  let offered = kind_key(&app.key, "offered");
  let on = kind_key(&app.key, "on");

  vec![
    (
      offered.clone(),
      json!({
        "key": offered,
        "declaredBy": DECLARED_BY,
        "description": format!("Whether the app is offered at and below this link. {said}"),
        "shape": "flag",
        "choices": [],
        "mode": "narrowing",
        "default": app.offered,
        "rules": true,
        "levels": ["platform", "unit"],
        "unitPermission": "manage",
        "personWriter": "heads",
        "titles": titles,
      }),
    ),
    (
      on.clone(),
      json!({
        "key": on,
        "declaredBy": DECLARED_BY,
        "description": format!("Whether the app is on where it is offered. {said}"),
        "shape": "flag",
        "choices": [],
        "mode": "nearest",
        "default": app.on,
        "rules": true,
        "levels": ["platform", "unit", "person"],
        "unitPermission": "manage",
        "personWriter": "both",
        "personRaises": true,
        "titles": titles,
      }),
    ),
  ]
}

/// The app's name by language, as a screen shows it (bmo-web's `docs/accounts.md`, 「The delegation chain」): each
/// locale of a name written by locale, or a plain name under the locale the manifest names, English where it names
/// none.
pub fn titles(app: &AppPart) -> Value {
  match &app.name {
    Text::Locales(names) => json!(names),
    Text::Plain(name) => json!({ app.language.as_deref().unwrap_or("en"): name.trim() }),
  }
}

impl Chain {
  /// The chain where no console stands: nothing is declared, written or asked.
  pub fn standalone() -> Self {
    Self {
      mode: PlatformMode::Standalone,
      ..Self::default()
    }
  }

  /// The chain as the data root's platform mode reaches it, the mode read once here: in standalone mode no account
  /// service is asked for; in console mode the one the environment names, else the one the data root's env file
  /// names, its address or token left empty where neither names it, and a token file that does not read kept as
  /// the reason every call is refused.
  pub fn of(data_root: &Path) -> Self {
    let mode = PlatformMode::read(data_root);

    if mode == PlatformMode::Standalone {
      return Self {
        mode,
        ..Self::default()
      };
    }

    let file = env_file(&data_root.join(ENV_FILE));
    let named = |name: &str| {
      std::env::var(name)
        .ok()
        .or_else(|| file.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    };
    let address = named(ADDRESS).unwrap_or_default();
    let (token, token_unread) = match (named(TOKEN), named(TOKEN_FILE)) {
      (Some(token), _) => (token, None),
      (None, Some(path)) => match std::fs::read_to_string(&path) {
        Ok(token) => (token.trim().to_owned(), None),
        Err(why) => (
          String::new(),
          Some(format!("the token file {path} that {TOKEN_FILE} names does not read: {why}")),
        ),
      },
      (None, None) => (String::new(), None),
    };

    Self {
      mode,
      address: address.trim_end_matches('/').to_owned(),
      token,
      token_unread,
      key: bmo_chain::identity_key(data_root, NAMESPACE).unwrap_or_default(),
    }
  }

  /// Whether an account service stands to be asked: console mode, with its address and its token named.
  pub fn is_named(&self) -> bool {
    self.mode == PlatformMode::Console && self.unnamed().is_none()
  }

  // Why no call on the chain may be made in console mode, where the account service's address or token is unnamed
  // or its token file does not read.
  fn unnamed(&self) -> Option<String> {
    if self.address.trim().is_empty() {
      Some(format!(
        "no account service is named: {ADDRESS} is set neither in the environment nor in {ENV_FILE} under the \
         data root"
      ))
    } else if let Some(why) = &self.token_unread {
      Some(format!("no account service token: {why}"))
    } else if self.token.trim().is_empty() {
      Some(format!(
        "no account service token is named: {TOKEN} or {TOKEN_FILE} is set neither in the environment nor in \
         {ENV_FILE} under the data root, or the token file is empty"
      ))
    } else {
      None
    }
  }

  /// Both settings of the app declared, a line said for each; or why the account service did not take one. In
  /// standalone mode nothing is asked, a line said for each; in console mode an unnamed account service or token
  /// refuses before anything is asked.
  pub fn declare(&self, app: &AppPart) -> Result<Vec<String>, String> {
    let chain = self.clone();
    let kinds = kinds(app);

    if self.mode == PlatformMode::Standalone {
      return Ok(
        kinds
          .iter()
          .map(|(key, _)| format!("{STANDALONE}: the setting {key} was not declared"))
          .collect(),
      );
    }

    if let Some(why) = self.unnamed() {
      return Err(why);
    }

    blocking("declaration's", async move {
      let mut said = Vec::new();

      for (key, kind) in kinds {
        chain.put_kind(&key, &kind).await?;
        said.push(format!("declared the setting {key} on the delegation chain"));
      }

      Ok::<_, String>(said)
    })?
  }

  /// Both settings of the app taken away from the delegation chain, with every link's word and rule of them, a line
  /// said for each; a setting no longer declared is said as already gone. In standalone mode nothing is asked, a
  /// line said for each; in console mode an unnamed account service or token refuses before anything is asked.
  pub fn withdraw(&self, app: &str) -> Result<Vec<String>, String> {
    let chain = self.clone();
    let keys = [kind_key(app, "offered"), kind_key(app, "on")];

    if self.mode == PlatformMode::Standalone {
      return Ok(keys.iter().map(|key| format!("{STANDALONE}: the setting {key} was left be")).collect());
    }

    if let Some(why) = self.unnamed() {
      return Err(why);
    }

    blocking("withdrawal's", async move {
      let mut said = Vec::new();

      for key in keys {
        let gone = chain.ask("DELETE", &key, None).await?;

        said.push(if gone {
          format!("took the setting {key} away from the delegation chain")
        } else {
          format!("the setting {key} stood on the delegation chain no longer")
        });
      }

      Ok::<_, String>(said)
    })?
  }

  // One kind put on the account service, answered 200.
  async fn put_kind(&self, key: &str, kind: &Value) -> Result<(), String> {
    self.ask("PUT", key, Some(kind)).await.map(|_| ())
  }

  // One call on a kind: a declaration put, or the kind taken away in this unit's name; true where it was done, false
  // where a kind taken away stood no longer.
  async fn ask(&self, method: &str, key: &str, kind: Option<&Value>) -> Result<bool, String> {
    let path = format!("/chain/kinds/{key}");
    let (status, said) = self.send(method, &path, &[("declared-by", DECLARED_BY)], kind).await?;

    if (200..300).contains(&status) {
      return Ok(true);
    }

    if method == "DELETE" && said["code"] == "no-such-kind" {
      return Ok(false);
    }

    Err(format!(
      "the account service did not take the setting {key}: {status} {}: {}",
      said["code"].as_str().unwrap_or("refused"),
      said["error"].as_str().unwrap_or_default()
    ))
  }

  /// One call on the account service under this unit's key and token, made once more under the token alone
  /// where the service refuses it with the key 401 or 403: its status and the JSON it answered, an empty
  /// body as null. The call is made where the address and the token are named, whatever the mode says.
  pub async fn send(
    &self,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
  ) -> Result<(u16, Value), String> {
    if let Some(why) = self.unnamed() {
      return Err(why.to_owned());
    }

    let keyed = self.sent(method, path, headers, body, !self.key.is_empty()).await?;

    if matches!(keyed.0, 401 | 403) && !self.key.is_empty() {
      return self.sent(method, path, headers, body, false).await;
    }

    Ok(keyed)
  }

  // The call sent once, under the token and, where `keyed`, under the unit's key beside it.
  async fn sent(
    &self,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
    keyed: bool,
  ) -> Result<(u16, Value), String> {
    let mut sent = Vec::new();

    if keyed {
      sent.push((CALLER_KEY, self.key.as_str()));
    }

    sent.extend_from_slice(headers);

    let call = Call {
      service: "account service",
      address: &self.address,
      method,
      token: &self.token,
      headers: &sent,
      body: body.map(Value::to_string).unwrap_or_default(),
    };
    let under = |base: &Uri| format!("{}{path}", base.path().trim_end_matches('/'));
    let (status, said) = exchange(call, under, None).await?;

    Ok((status.as_u16(), said))
  }

  /// Whether the relation holds: `POST /relations/check`. A refusal or a failure is the error, never a hold.
  pub async fn holds(&self, subject: &str, relation: &str, object: &str) -> Result<bool, String> {
    let asked = json!({ "subject": subject, "relation": relation, "object": object });
    let (status, said) = self.send("POST", "/relations/check", &[], Some(&asked)).await?;

    match said["allowed"].as_bool() {
      Some(allowed) if status == 200 => Ok(allowed),
      _ => Err(format!("the account service answered {status} to the relation check")),
    }
  }

  /// The objects of a kind a subject holds a relation on: `POST /relations/objects`, every one of the kind or those
  /// named.
  pub async fn held_of(&self, subject: &str, relation: &str, kind: &str) -> Result<Held, String> {
    let asked = json!({ "subject": subject, "relation": relation, "kind": kind });
    let (status, said) = self.send("POST", "/relations/objects", &[], Some(&asked)).await?;

    if status != 200 {
      return Err(format!("the account service answered {status} to the objects asked"));
    }

    if said["every"].as_bool() == Some(true) {
      return Ok(Held::Every);
    }

    Ok(Held::Only(
      said["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().and_then(|name| name.split_once(':')).map(|(_, id)| id.to_owned()))
        .collect(),
    ))
  }

  /// Whether the account stands: false only where the account service says it names no user, and an error where it
  /// did not say either.
  pub async fn stands(&self, account: &str) -> Result<bool, String> {
    Ok(self.home_of(account).await?.is_some())
  }

  /// The first head of the company who has not left and is not `gone`; none where it has no such head.
  pub async fn head(&self, company: &str, gone: &str) -> Result<Option<String>, String> {
    let said = self.unit(company).await?;

    for head in ids(&said["heads"]).filter(|head| *head != gone) {
      // A head standing in a unit below is named as left by that unit alone.
      let Some(home) = self.home_of(head).await? else {
        continue;
      };

      if !ids(&self.unit(&home.to_string()).await?["left"]).any(|left| left == head) {
        return Ok(Some(head.to_owned()));
      }
    }

    Ok(None)
  }

  // The unit the account stands in; none only where the account service says it names no user.
  async fn home_of(&self, account: &str) -> Result<Option<i64>, String> {
    let (status, said) = self.send("GET", &format!("/users/{account}/unit"), &[], None).await?;

    match (status, said["unit"]["id"].as_i64()) {
      (200, Some(unit)) => Ok(Some(unit)),
      (404, _) if said["code"] == "no-such-user" => Ok(None),
      _ => Err(format!("the account service answered {status} to the account {account} asked")),
    }
  }

  async fn unit(&self, unit: &str) -> Result<Value, String> {
    let (status, said) = self.send("GET", &format!("/units/{unit}"), &[], None).await?;

    if status != 200 {
      return Err(format!("the account service answered {status} to the unit {unit} asked"));
    }

    Ok(said)
  }

  /// A relation written on an object of this unit's own (`PUT /relations` under its key): why where the account
  /// service did not take it. In standalone mode nothing is written, said as such.
  pub async fn relate(&self, line: (&str, &str, &str)) -> Result<String, String> {
    self.write(line).await.map_err(Unwritten::said)
  }

  /// The same, the failure told by whether asking again may be taken: the account service not answering, failing or
  /// refusing for now is `Later`, and a refusal of the line itself is `Refused`.
  pub async fn write(&self, (subject, relation, object): (&str, &str, &str)) -> Result<String, Unwritten> {
    if self.mode == PlatformMode::Standalone {
      return Ok(format!("{STANDALONE}: the relation {subject} {relation} {object} was left be"));
    }

    let asked = json!({ "subject": subject, "relation": relation, "object": object });
    let (status, said) =
      self.send("PUT", "/relations", &[], Some(&asked)).await.map_err(Unwritten::Later)?;

    if (200..300).contains(&status) {
      return Ok(format!("wrote the relation {subject} {relation} {object}"));
    }

    let why = format!(
      "the account service did not take the relation {subject} {relation} {object}: {status} {}: {}",
      said["code"].as_str().unwrap_or("refused"),
      said["error"].as_str().unwrap_or_default()
    );

    // A refusal for now: the service failing, asked too early or too often, or timing the call out.
    Err(if status >= 500 || matches!(status, 408 | 425 | 429) {
      Unwritten::Later(why)
    } else {
      Unwritten::Refused(why)
    })
  }
}

/// Why a relation was not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unwritten {
  /// The account service did not answer, failed, or refused for now: asking again may be taken.
  Later(String),
  /// The account service refused the line itself: asking again does not change it.
  Refused(String),
}

impl Unwritten {
  /// The reason, as a line.
  pub fn said(self) -> String {
    match self {
      Self::Later(why) | Self::Refused(why) => why,
    }
  }
}

/// The objects of one kind a subject holds a relation on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
  /// Every object of the kind.
  Every,
  /// These ids alone.
  Only(BTreeSet<String>),
}

// The user ids of a list the account service answers.
fn ids(list: &Value) -> impl Iterator<Item = &str> {
  list.as_array().into_iter().flatten().filter_map(Value::as_str)
}

// The `KEY=VALUE` lines of the deployment's env file, each value verbatim after its line's first `=`, as the data
// root's secret files are written: a dotenv reader would reinterpret a quote, a `#` or a `$` in a token.
fn env_file(path: &Path) -> Vec<(String, String)> {
  std::fs::read_to_string(path)
    .unwrap_or_default()
    .lines()
    .filter_map(|line| line.split_once('='))
    .map(|(key, value)| (key.trim().to_owned(), value.to_owned()))
    .collect()
}
