//! An app's two settings declared on the account service's delegation chain as its tool is put, or from its unit's
//! declaration file where the app is a screen alone (docs/api.md, 「An app on the delegation chain」): whether the
//! app is offered, which a link below only narrows, and whether it is on, which the nearest link decides and a
//! person's own link only raises. The host reads neither; a session's issuer resolves them.

use std::path::Path;

use bmo_tool::manifest::{AppPart, Text};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::{Request, Uri};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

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
    }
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

    // A thread of its own, so a put asked from inside a runtime blocks no runtime's thread.
    std::thread::spawn(move || {
      let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|why| why.to_string())?;

      runtime.block_on(async {
        let mut said = Vec::new();

        for (key, kind) in kinds {
          chain.put_kind(&key, &kind).await?;
          said.push(format!("declared the setting {key} on the delegation chain"));
        }

        Ok(said)
      })
    })
    .join()
    .map_err(|_| "the declaration's thread failed".to_owned())?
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

    std::thread::spawn(move || {
      let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|why| why.to_string())?;

      runtime.block_on(async {
        let mut said = Vec::new();

        for key in keys {
          let gone = chain.ask("DELETE", &key, None).await?;

          said.push(if gone {
            format!("took the setting {key} away from the delegation chain")
          } else {
            format!("the setting {key} stood on the delegation chain no longer")
          });
        }

        Ok(said)
      })
    })
    .join()
    .map_err(|_| "the withdrawal's thread failed".to_owned())?
  }

  // One kind put on the account service, answered 200.
  async fn put_kind(&self, key: &str, kind: &Value) -> Result<(), String> {
    self.ask("PUT", key, Some(kind)).await.map(|_| ())
  }

  // One call on a kind: a declaration put, or the kind taken away in this unit's name; true where it was done, false
  // where a kind taken away stood no longer.
  async fn ask(&self, method: &str, key: &str, kind: Option<&Value>) -> Result<bool, String> {
    let address = &self.address;
    let base: Uri = address
      .parse()
      .map_err(|why| format!("the account service address `{address}` does not read: {why}"))?;
    let host = base
      .host()
      .ok_or_else(|| format!("the account service address `{address}` names no host"))?
      .to_owned();
    let port = base.port_u16().unwrap_or(80);
    let path = format!("{}/chain/kinds/{key}", base.path().trim_end_matches('/'));
    let stream = TcpStream::connect((host.as_str(), port))
      .await
      .map_err(|why| format!("the account service at {address} is out of reach: {why}"))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
      .await
      .map_err(|why| format!("the account service at {address} could not be spoken to: {why}"))?;

    tokio::spawn(connection);

    let request = Request::builder()
      .method(method)
      .uri(path)
      .header("host", format!("{host}:{port}"))
      .header("authorization", format!("Bearer {}", self.token))
      .header("content-type", "application/json")
      .header("declared-by", DECLARED_BY)
      .body(Full::new(Bytes::from(kind.map(Value::to_string).unwrap_or_default())))
      .map_err(|why| format!("the call on {key} could not be built: {why}"))?;
    let answer = sender
      .send_request(request)
      .await
      .map_err(|why| format!("the account service at {address} is out of reach: {why}"))?;
    let status = answer.status();
    let body = answer
      .into_body()
      .collect()
      .await
      .map_err(|why| format!("the account service at {address} answered unreadably: {why}"))?
      .to_bytes();

    if status.is_success() {
      return Ok(true);
    }

    let said: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

    if method == "DELETE" && said["code"] == "no-such-kind" {
      return Ok(false);
    }

    Err(format!(
      "the account service did not take the setting {key}: {status} {}: {}",
      said["code"].as_str().unwrap_or("refused"),
      said["error"].as_str().unwrap_or_default()
    ))
  }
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
