//! The host's console face (docs/api.md, 「The console face」): bmo-chat's `bmo-console-face` built from the
//! host's declaration in `console/declaration.json` and the folder the build of `console/` wrote.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use bmo_console_face::{BundleFolder, Call, Console, ConsoleCredential, ConsoleFace, ConsoleFaceError};

use crate::account::{Account, Admission, HOST};

/// The manifest fields the host decides, as the declaration file holds them.
pub const DECLARATION: &str = include_str!("../../console/declaration.json");

/// The files the build of `console/` writes that the manifest names.
const MODULE_FILE: &str = "module.js";
const STYLESHEET_FILE: &str = "style.css";
const WORDS_FILE: &str = "words.json";

/// The console as a unit calling under a key of its own: the key's unit may view the host, as the account service
/// answers it. Where no account service judges, no key is the console's.
struct KeyedConsole(Account);

#[async_trait]
impl Console for KeyedConsole {
  async fn admits(&self, key: &str, _: &Call<'_>) -> bool {
    matches!(self.0.admit(key, "viewer", HOST, None).await, Some(Admission::Held(_)))
  }
}

/// The face of the host's declaration over the bundle in the folder, guarded by the console token and by the key of
/// the unit the account service says may view the host; why where the folder does not read or the manifest does not
/// keep the contract.
pub fn face(folder: &Path, token: &str, account: &Account) -> Result<ConsoleFace, ConsoleFaceError> {
  let bundle = BundleFolder::new(folder, MODULE_FILE, WORDS_FILE).with_stylesheet(STYLESHEET_FILE);
  let credential =
    ConsoleCredential::new(token).with_console(std::sync::Arc::new(KeyedConsole(account.clone())));

  ConsoleFace::new(DECLARATION, &bundle, credential)
}

/// The folder a release's bundle stands in: `console-bundle/` in the folder above the one holding the binary, apart
/// from the screen's sources in `console/`.
pub fn bundle_beside_binary() -> Option<PathBuf> {
  let binary = std::env::current_exe().ok()?;

  Some(binary.parent()?.parent()?.join("console-bundle"))
}
