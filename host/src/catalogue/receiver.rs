//! The receiver the host places items into (docs/catalogue.md, 「The receiver」): registered by the issuer and kept
//! under the data root, so it stands over a restart.

use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bmo_console_face::OWNER_KEY_HEADER;
use bmo_pocket_client::catalogue::{
  CheckRequest, HeldRequest, ItemReceiver, OwnItem, OwnItemQuery, PlaceRequest, ReviewRun,
  ReviewRunRequest, SettleRequest, TranslationRun, TranslationRunRequest,
};
use http::StatusCode;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::{Host, Url};

use super::refused::Refused;
use crate::files;

fn file(data_root: &Path) -> PathBuf {
  data_root.join("tool-host").join("receiver.json")
}

/// Why an address cannot be called: it is called with the host's own key, so only an `http` address of this machine
/// stands.
pub fn fault(address: &str) -> Option<String> {
  let local = Url::parse(address).ok().is_some_and(|url| {
    url.scheme() == "http"
      && url.username().is_empty()
      && url.password().is_none()
      && url.query().is_none()
      && url.fragment().is_none()
      && match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => IpAddr::from(ip).is_loopback(),
        Some(Host::Ipv6(ip)) => IpAddr::from(ip).is_loopback(),
        None => false,
      }
  });

  (!local).then(|| format!("{address:?} is no http address of this machine"))
}

/// The receiver registered, replacing what stood.
pub fn keep(data_root: &Path, receiver: &ItemReceiver) -> Result<(), String> {
  let text = serde_json::to_string(receiver).map_err(|why| why.to_string())?;

  files::write_whole(&file(data_root), text.as_bytes())
    .map_err(|why| format!("the receiver could not be kept: {why}"))
}

/// The receiver that stands, none where none was registered or its file does not read.
pub fn kept(data_root: &Path) -> Option<ItemReceiver> {
  serde_json::from_str(&fs::read_to_string(file(data_root)).ok()?).ok()
}

/// The receiver as the host calls it, with the host's own key: a refusal of its reaches the caller as it was said.
#[derive(Clone, Debug)]
pub struct Receiver {
  address: Url,
  key: String,
  client: reqwest::Client,
}

/// The longest one call is waited for: a placing builds on a person's PC, and a review and a translation wait on a
/// model.
const WAIT: Duration = Duration::from_secs(20 * 60);

impl Receiver {
  /// The registered receiver, refused `no-receiver` where none stands.
  pub fn of(data_root: &Path, key: &str) -> Result<Self, Refused> {
    let none = || Refused::no_receiver("No receiver of installed items is registered with this host");
    let address = kept(data_root).and_then(|one| Url::parse(&one.address).ok()).ok_or_else(none)?;
    let client = reqwest::Client::builder()
      .timeout(WAIT)
      .connect_timeout(Duration::from_secs(10))
      .no_proxy()
      .build()
      .map_err(|why| Refused::failed(format!("no client for the receiver: {why}")))?;

    Ok(Self {
      address,
      key: key.to_owned(),
      client,
    })
  }

  pub async fn check(&self, account: &str, app: &str, asked: &CheckRequest) -> Result<(), Refused> {
    self.installed(account, app, "check", asked).await
  }

  pub async fn place(&self, account: &str, app: &str, asked: &PlaceRequest) -> Result<(), Refused> {
    self.installed(account, app, "place", asked).await
  }

  pub async fn remove(&self, account: &str, app: &str, asked: &HeldRequest) -> Result<(), Refused> {
    self.installed(account, app, "remove", asked).await
  }

  pub async fn adopt(&self, account: &str, app: &str, asked: &HeldRequest) -> Result<(), Refused> {
    self.installed(account, app, "adopt", asked).await
  }

  pub async fn settle(&self, account: &str, app: &str, asked: &SettleRequest) -> Result<(), Refused> {
    self.installed(account, app, "settle", asked).await
  }

  /// The files of an item of the account's own.
  pub async fn own_item(
    &self,
    account: &str,
    kind: &str,
    name: &str,
    asked: &OwnItemQuery,
  ) -> Result<OwnItem, Refused> {
    let url = self.url(&["own-items", account, kind, name])?;

    read(self.sent(self.client.get(url).query(asked)).await?).await
  }

  pub async fn review_run(&self, asked: &ReviewRunRequest) -> Result<ReviewRun, Refused> {
    let url = self.url(&["review-runs"])?;

    read(self.sent(self.client.post(url).json(asked)).await?).await
  }

  /// A translation for `person`, whose logins the receiver picks from.
  pub async fn translation_run(
    &self,
    person: &str,
    asked: &TranslationRunRequest,
  ) -> Result<TranslationRun, Refused> {
    let url = self.url(&["translation-runs"])?;
    let request = self.client.post(url).header(OWNER_KEY_HEADER, person).json(asked);

    read(self.sent(request).await?).await
  }

  async fn installed(
    &self,
    account: &str,
    app: &str,
    verb: &str,
    asked: &impl Serialize,
  ) -> Result<(), Refused> {
    let url = self.url(&["installed-items", account, app, verb])?;

    self.sent(self.client.post(url).json(asked)).await.map(|_| ())
  }

  fn url(&self, segments: &[&str]) -> Result<Url, Refused> {
    let mut url = self.address.clone();

    url
      .path_segments_mut()
      .map_err(|()| Refused::failed("the receiver's address takes no path"))?
      .pop_if_empty()
      .extend(segments);
    Ok(url)
  }

  async fn sent(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response, Refused> {
    let answer = request.bearer_auth(&self.key).send().await.map_err(|why| {
      eprintln!("catalogue: the receiver was not reached: {why}");
      Refused::new(
        StatusCode::BAD_GATEWAY,
        "upstream-failed",
        "The receiver of installed items was not reached",
      )
    })?;
    let status = answer.status();

    if status.is_success() {
      return Ok(answer);
    }

    let said: Value = answer.json().await.unwrap_or_default();
    let message = match said["error"].as_str() {
      Some(message) => message.to_owned(),
      None => format!("the receiver of installed items answered {}", status.as_u16()),
    };

    // The receiver refusing the host's own key is no refusal of the person's sign-in.
    if status == StatusCode::UNAUTHORIZED {
      return Err(Refused::new(StatusCode::BAD_GATEWAY, "upstream-failed", message));
    }

    let code = match (said["code"].as_str(), status) {
      (Some(code), _) => code.to_owned(),
      (None, StatusCode::BAD_REQUEST) => "bad-request".to_owned(),
      (None, StatusCode::NOT_FOUND) => "not-found".to_owned(),
      (None, _) => "upstream-failed".to_owned(),
    };

    Err(Refused::new(status, code, message))
  }
}

async fn read<T: DeserializeOwned>(answer: reqwest::Response) -> Result<T, Refused> {
  answer
    .json()
    .await
    .map_err(|why| Refused::failed(format!("the receiver's answer does not read: {why}")))
}
