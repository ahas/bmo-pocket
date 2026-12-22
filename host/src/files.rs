//! Writing and locking the host's files: a lock held on a file, and a file written whole or not at all.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// A file's lock, held until it is dropped.
pub struct Locked(File);

impl Drop for Locked {
  fn drop(&mut self) {
    // SAFETY: an unlock of the descriptor this value owns; an error is no harm, as closing it unlocks too.
    unsafe {
      libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
    }
  }
}

// The lock on `file` in `folder`, both made where they are not, and waited for.
pub(crate) fn lock(folder: &Path, file: &str) -> io::Result<Locked> {
  fs::create_dir_all(folder)?;

  let file = OpenOptions::new().create(true).truncate(false).write(true).open(folder.join(file))?;

  // SAFETY: a lock on the descriptor `file` owns, which it keeps until `Locked` is dropped.
  if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
    return Err(io::Error::last_os_error());
  }

  Ok(Locked(file))
}

// The name a file is written under beside its place: a dot's, which no reader of the folder takes.
fn staged(path: &Path, suffix: &str) -> PathBuf {
  let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();

  path.with_file_name(format!(".{name}.{suffix}"))
}

// A file written whole: beside its place under a name of its own, then renamed over the old.
pub(crate) fn write_whole(path: &Path, contents: &[u8]) -> io::Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }

  let staged = staged(path, "next");

  fs::write(&staged, contents)?;
  fs::rename(&staged, path)
}

// A file written whole into a folder that stands, readable by the host's user alone and on the disk before it takes
// its place.
pub(crate) fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
  let staged = staged(path, "tmp");

  // One a write that never finished left behind.
  match fs::remove_file(&staged) {
    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
    _ => {}
  }

  let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&staged)?;

  file.write_all(contents)?;
  file.sync_all()?;
  fs::rename(&staged, path)
}
