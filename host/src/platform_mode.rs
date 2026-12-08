//! The platform mode the deployment judges permissions in (docs/api.md, 「The platform mode」): `standalone` or
//! `console`, the bare word bmo-web's install keeps in the data root's `env/platform-mode`. It is read once, as a
//! verb that reaches the account service starts, and never inferred from anything else.

use std::path::Path;

/// The file under the data root the mode is kept in.
pub const FILE: &str = "env/platform-mode";

/// How the account service's delegation chain is reached: not at all where no console stands, and hostilely where
/// one does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlatformMode {
  /// No console and no account service stand: nothing is declared on or taken off the delegation chain.
  Standalone,
  /// The console stands: every call on the delegation chain is made, and refused where it cannot be.
  #[default]
  Console,
}

impl PlatformMode {
  /// The mode the data root's file names: its text trimmed, `standalone` or `console`. A file missing, unreadable,
  /// empty or naming any other word is console mode, said in one line on standard error.
  pub fn read(data_root: &Path) -> Self {
    let file = data_root.join(FILE);

    match std::fs::read_to_string(&file).as_deref().map(str::trim) {
      Ok("standalone") => Self::Standalone,
      Ok("console") => Self::Console,
      _ => {
        eprintln!("pocket: {} names no platform mode, so pocket judges as console mode", file.display());
        Self::Console
      }
    }
  }
}
