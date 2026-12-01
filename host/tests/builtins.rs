//! The store's built-in extensions (docs/catalogue.md, 「Built-in extensions」): a service's
//! `bmo-extension.toml` read and checked, its record stood beside the companies' catalogues with its app's two
//! settings on the delegation chain, every record listed, a withdrawal taking both away, and a check that keeps
//! nothing.

use std::fs;
use std::path::Path;

use mcp_host::builtin;

use crate::registry::AccountService;

// A screen-only service's manifest: no publisher given, so the platform's own stands.
const NOTE: &str = "name = \"note\"\ndisplay_name = \"Notes\"\ndescription = \"Notes the person keeps.\"\nversion = \"1.0.0\"\nicon_name = \"i-material-symbols-edit-note-outline\"\ncategories = [\"app\"]\nrepository = \"https://github.com/ahas/bmo-note\"\n\n[contributes]\napps = [\"note\"]\nmemory_packs = [\"note.when\"]\n";

// The manifest written in `dir`, with `icon.svg` beside it where `svg` is given.
fn wrote(dir: &Path, manifest: &str, svg: Option<&str>) -> std::path::PathBuf {
  let file = dir.join("bmo-extension.toml");

  fs::write(&file, manifest).unwrap();

  if let Some(svg) = svg {
    fs::write(dir.join("icon.svg"), svg).unwrap();
  }

  file
}

#[test]
fn a_built_in_manifest_is_read_as_a_record_with_its_names_and_its_texts() {
  let dir = tempfile::tempdir().unwrap();
  let both = NOTE.replace("icon_name =", "icon = \"icon.svg\"\nicon_name =");
  let manifest = wrote(dir.path(), &both, Some("<svg xmlns=\"http://www.w3.org/2000/svg\"/>"));
  let built = builtin::read(&manifest, "note").unwrap();

  assert_eq!((built.name.as_str(), built.publisher.as_str()), ("note", "bmo"));
  assert_eq!((built.title.as_str(), built.description.as_str()), ("Notes", "Notes the person keeps."));
  assert_eq!(built.titles.get("en").map(String::as_str), Some("Notes"));
  assert_eq!(built.icon_name.as_deref(), Some("i-material-symbols-edit-note-outline"));
  assert_eq!(
    built.icon_svg.as_deref(),
    Some("<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
    "the icon beside the manifest is read with it"
  );
  assert_eq!(built.contributes.apps, vec!["note".to_owned()]);
  assert_eq!(built.service, "note");

  let refused = |manifest: &str| builtin::read(&wrote(dir.path(), manifest, None), "x").unwrap_err();

  assert!(refused("name = \"Notes\"\n\n[contributes]\napps = [\"note\"]\n").contains("extension's name"));
  assert!(
    refused("name = \"note\"\ncolour = \"red\"\n\n[contributes]\napps = [\"note\"]\n").contains("colour")
  );
  let category =
    refused("name = \"note\"\ncategories = [\"widget\"]\n\n[contributes]\napps = [\"note\"]\n");

  assert!(category.contains("no category"), "{category}");
  assert!(
    refused("name = \"note\"\nrepository = \"http://example.com\"\n\n[contributes]\napps = [\"note\"]\n")
      .contains("https"),
    "a repository the store cannot follow"
  );
  assert!(refused("name = \"note\"\n").contains("contributes nothing"));
  assert!(
    refused("name = \"note\"\nicon = \"icon.png\"\n\n[contributes]\napps = [\"note\"]\n")
      .contains("SVG file"),
    "an icon of no kind the store can show"
  );
  let empty = tempfile::tempdir().unwrap();
  let named = "name = \"note\"\nicon = \"icon.svg\"\n[contributes]\napps = [\"note\"]\n";

  assert!(
    builtin::read(&wrote(empty.path(), named, None), "note")
      .unwrap_err()
      .contains("icon.svg"),
    "an icon the repository does not hold beside it"
  );
}

#[test]
fn a_built_in_is_declared_listed_and_withdrawn_with_its_app_settings() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let manifest = wrote(dir.path(), NOTE, None);
  let chain = service.chain();
  let said = &mut Vec::new();

  let built = builtin::declare(dir.path(), Some(&chain), &manifest, "note", false, said).unwrap();

  assert_eq!(built.publisher, "bmo");
  assert!(dir.path().join("tool-host").join("built-in").join("note.json").is_file());

  let kept = service.kept();

  assert_eq!(
    kept.iter().map(|one| one.0.as_str()).collect::<Vec<_>>(),
    ["/chain/kinds/app.note.offered", "/chain/kinds/app.note.on"],
    "a built-in stands the app the store switches"
  );
  assert_eq!(kept[0].2["declaredBy"], "pocket");
  assert_eq!(kept[0].2["default"], true, "a built-in is offered where no link says otherwise");
  assert_eq!(kept[1].2["default"], true, "a built-in is on until it is switched off");
  assert_eq!(kept[0].2["titles"], serde_json::json!({ "en": "Notes" }));

  let listed = builtin::list(dir.path());

  assert_eq!(listed.len(), 1);
  assert_eq!(listed[0].contributes.memory_packs, vec!["note.when".to_owned()]);

  assert_eq!(builtin::name_of(&manifest).unwrap(), "note", "the manifest is what names the extension");

  builtin::withdraw(dir.path(), Some(&chain), &builtin::name_of(&manifest).unwrap(), &mut Vec::new())
    .unwrap();

  assert!(builtin::list(dir.path()).is_empty(), "the record goes with the withdrawal");
  assert_eq!(service.kept()[2..].len(), 2, "both settings are asked of again");
}

#[test]
fn a_check_reads_a_manifest_where_it_stands_and_keeps_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let manifest = wrote(dir.path(), NOTE, None);

  assert!(!dir.path().join("tool-host").join("built-in").join("note.json").exists());
  builtin::declare(dir.path(), None, &manifest, "note", true, &mut Vec::new()).unwrap();

  assert!(!dir.path().join("tool-host").exists(), "a check writes no record");
  assert!(
    builtin::declare(dir.path(), None, &manifest, "note", false, &mut Vec::new())
      .unwrap_err()
      .contains("no account service is named"),
    "a built-in with no account service before it declares nothing"
  );
  assert!(
    builtin::withdraw(dir.path(), None, "note", &mut Vec::new()).is_ok(),
    "a withdrawal on a machine with no account service says so and goes on"
  );
}
