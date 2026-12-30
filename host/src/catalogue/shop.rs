//! What a change of the catalogue is done with: the host, whose account service judges it, the data root the
//! records stand under and the receiver items are placed into.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::Catalogue;
use super::judge::{Judge, Reader};
use super::receiver::Receiver;
use super::refused::Refused;
use super::upstreams::Upstreams;
use super::view;
use crate::handler::Host;

#[derive(Clone)]
pub struct Shop {
  host: Arc<Host>,
  data_root: PathBuf,
}

impl Shop {
  pub fn new(host: Arc<Host>, data_root: PathBuf) -> Self {
    Self { host, data_root }
  }

  pub fn judge(&self) -> Result<Judge<'_>, Refused> {
    Judge::of(&self.host.account)
  }

  /// The registered receiver, called with the key the host asks the account service under.
  pub fn receiver(&self) -> Result<Receiver, Refused> {
    Receiver::of(&self.data_root, &self.judge()?.relations().key)
  }

  pub fn data_root(&self) -> &Path {
    &self.data_root
  }

  pub fn upstreams(&self) -> &Upstreams {
    &self.host.upstreams
  }

  pub fn catalogue(&self, reader: &Reader) -> Result<Catalogue, Refused> {
    view::catalogue_of(&self.data_root, reader)
  }
}
