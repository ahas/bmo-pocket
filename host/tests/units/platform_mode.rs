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

/// The `platform-mode` step this repository's deployment runs before the flip, as its declaration carries it.
fn deploy_step() -> String {
  let declaration =
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../testbed.toml")).unwrap();
  let declared: toml::Value = toml::from_str(&declaration).unwrap();
  let steps = declared["deploy"]["step"].as_array().expect("the declaration's deploy steps");
  let step = steps
    .iter()
    .find(|step| step["id"].as_str() == Some("platform-mode"))
    .expect("the platform-mode step");
  assert_eq!(
    step["phase"].as_str(),
    Some("before-flip"),
    "written before any unit of the release starts"
  );
  step["command"].as_str().expect("the step's command").to_owned()
}

/// The step run over the data root `root`, as a deployment runs it.
fn deployed(root: &std::path::Path) {
  let ran = std::process::Command::new("sh")
    .arg("-c")
    .arg(deploy_step())
    .env("BMO_DATA_DIR", root)
    .stdin(std::process::Stdio::null())
    .status()
    .expect("the step runs");
  assert!(ran.success(), "the step ended {ran}");
}

/// A deployment writes the mode the install input declares by default, `console`, where the data root holds no
/// word for it, so no unit starts on a value nobody wrote; a word written there is left as it stands.
#[test]
fn a_deployment_writes_the_declared_mode_where_none_stands_and_keeps_a_written_one() {
  let scratch = tempfile::tempdir().unwrap();
  let root = scratch.path();
  let file = root.join("env/platform-mode");
  let _ = std::fs::remove_dir_all(root.join("env"));

  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "console\n", "a fresh data root");
  assert_eq!(PlatformMode::read(root), PlatformMode::Console);

  std::fs::write(&file, " \n").unwrap();
  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "console\n", "a file holding no word");

  std::fs::write(&file, "standalone\n").unwrap();
  deployed(root);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "standalone\n", "a written word stands");
  assert_eq!(PlatformMode::read(root), PlatformMode::Standalone);
  drop(scratch);
}
