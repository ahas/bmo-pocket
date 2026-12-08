use std::fs;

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
