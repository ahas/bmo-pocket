//! Where the host's and `bmo-pocket`'s files stand where no word names them: the data root and the user's runtime
//! directory, each refused where the variables that place it are unset.

use std::path::PathBuf;

/// The data root: the one named, else `.local/share/bmo/data` under `HOME`, as the deployment declares it
/// (`testbed.toml`, `data_root`); why where neither is set.
pub fn data_root(named: Option<PathBuf>) -> Result<PathBuf, String> {
  if let Some(named) = named {
    return Ok(named);
  }

  set("HOME").map(|home| home.join(".local/share/bmo/data")).ok_or_else(|| {
    "no data root: neither --data-root nor BMO_DATA_DIR names one, and HOME is not set".to_owned()
  })
}

/// The user's runtime directory, where the sockets of this machine's services stand; why where `XDG_RUNTIME_DIR` is
/// not set.
pub fn runtime_dir() -> Result<PathBuf, String> {
  set("XDG_RUNTIME_DIR").ok_or_else(|| "no runtime directory: XDG_RUNTIME_DIR is not set".to_owned())
}

// A variable of the environment as a path, where it is set and not empty.
fn set(name: &str) -> Option<PathBuf> {
  std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}
