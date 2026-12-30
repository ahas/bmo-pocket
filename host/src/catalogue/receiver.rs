//! The receiver the host places items into (docs/catalogue.md, 「The receiver」): registered by the issuer and kept
//! under the data root, so it stands over a restart.

use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use bmo_pocket_client::catalogue::ItemReceiver;
use url::{Host, Url};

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
