use std::fs;
use std::path::Path;

use bmo_app_testing::platform_mode_step;
use mcp_host::platform_mode::{FILE, PlatformMode};

// The mode a data root keeping `word` in its platform-mode file is read as.
fn read(word: Option<&str>) -> PlatformMode {
  let root = tempfile::tempdir().unwrap();

  if let Some(word) = word {
    fs::create_dir_all(root.path().join("env")).unwrap();
    fs::write(root.path().join(FILE), word).unwrap();
  }

  PlatformMode::read(root.path())
}

#[test]
fn the_kept_word_names_the_mode_trimmed() {
  assert_eq!(read(Some("standalone\n")), PlatformMode::Standalone);
  assert_eq!(read(Some(" console ")), PlatformMode::Console);
}

#[test]
fn a_missing_empty_or_unknown_word_is_console_mode_never_standalone() {
  assert_eq!(read(None), PlatformMode::Console);
  assert_eq!(read(Some("")), PlatformMode::Console);
  assert_eq!(read(Some("Standalone")), PlatformMode::Console);
  assert_eq!(read(Some("personal")), PlatformMode::Console);

  let unreadable = tempfile::tempdir().unwrap();

  fs::create_dir_all(unreadable.path().join(FILE)).unwrap();
  assert_eq!(PlatformMode::read(unreadable.path()), PlatformMode::Console);
}

/// A deployment writes the mode the install input declares by default where the data root holds no word for
/// it, so no unit starts on a value nobody wrote.
#[test]
fn a_deployment_writes_the_declared_mode_where_none_stands_and_keeps_a_written_one() {
  platform_mode_step(
    &Path::new(env!("CARGO_MANIFEST_DIR")).join("../testbed.toml"),
    PlatformMode::read,
    PlatformMode::Console,
    PlatformMode::Standalone,
  );
}
