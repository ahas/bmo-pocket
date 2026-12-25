//! The store's built-in extensions (docs/catalogue.md, 「Built-in extensions」): a service's
//! `bmo-extension.toml` read and checked, its record stood beside the companies' catalogues with its app's two
//! settings on the delegation chain, every record listed, a withdrawal taking both away, and a check that keeps
//! nothing.

use std::fs;
use std::path::Path;

use mcp_host::builtin;
use mcp_host::chain::Chain;
use mcp_host::platform_mode::PlatformMode;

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

// A service's tool, with one entry, declaring its app; its skill; and its holder line, beside its manifest.
const TOOL: &str = "[tool]\nname = \"note\"\nprotocol = 1\nrun = [\"note-tool\"]\n\n[app]\nkey = \"note\"\nname = \"Notes\"\ndescription = \"Keeping and finding one's notes.\"\n\n[[entry]]\nnamespace = \"bmo\"\nname = \"note_find\"\ntitle = \"Find notes\"\ndescription = \"The person's notes that match the words.\"\ninput = \"note_find.json\"\ncapabilities = [\"room.tools\"]\n";
const SKILL: &str = "---\nname: bmo-note\ndescription: How the note entries work: read and write one person's notes.\n---\n\nBody.\n";
const HOLDER: &str = "held_by = \"note\"\n\n[[memory]]\nkey = \"note.when\"\ntype = \"tip\"\nsituations = [\"a note to keep or find\"]\ntext = \"Keep and find notes with bmo/note_*.\"\n\n[[memory]]\nkey = \"note.other\"\ntext = \"Not named by the manifest.\"\n";

#[test]
fn a_built_in_tells_each_thing_it_contributes_by_its_service_s_own_files() {
  let dir = tempfile::tempdir().unwrap();
  let named = NOTE.replace(
    "apps = [\"note\"]",
    "apps = [\"note\"]\ntools = [\"note\", \"missing\"]\nskills = [\"bmo-note\"]",
  );
  let manifest = wrote(dir.path(), &named, None);

  fs::create_dir_all(dir.path().join("tools/note")).unwrap();
  fs::write(dir.path().join("tools/note/tool.toml"), TOOL).unwrap();
  fs::create_dir_all(dir.path().join("skills/bmo-note")).unwrap();
  fs::write(dir.path().join("skills/bmo-note/SKILL.md"), SKILL).unwrap();
  fs::create_dir_all(dir.path().join("deploy")).unwrap();
  fs::write(dir.path().join("deploy/brain-holder.toml"), HOLDER).unwrap();

  let built = builtin::read(&manifest, "note").unwrap();
  let told = |point: &str, name: &str| built.about.get(point).and_then(|one| one.get(name)).cloned();

  assert_eq!(
    told("tools", "note").as_deref(),
    Some("Find notes: The person's notes that match the words.")
  );
  assert_eq!(told("tools", "missing"), None, "a tool the repository does not hold tells nothing");
  assert_eq!(told("apps", "note").as_deref(), Some("Keeping and finding one's notes."));
  assert_eq!(
    told("skills", "bmo-note").as_deref(),
    Some("How the note entries work: read and write one person's notes.")
  );
  assert_eq!(
    told("memory_packs", "note.when").as_deref(),
    Some("Keep and find notes with bmo/note_*.")
  );
  assert_eq!(built.memories.len(), 1, "only the lessons the manifest names: {:?}", built.memories);
  assert_eq!(built.memories[0].situations, ["a note to keep or find"]);

  let bare = tempfile::tempdir().unwrap();
  let alone = builtin::read(&wrote(bare.path(), NOTE, None), "note").unwrap();

  assert_eq!(
    alone.about.get("apps").and_then(|one| one.get("note")).map(String::as_str),
    Some("Notes the person keeps."),
    "the app the extension is is told by the extension's own description where no tool declares it"
  );
  assert!(alone.memories.is_empty() && !alone.about.contains_key("memory_packs"));
}

#[test]
fn a_holder_line_of_the_old_form_stands_on_its_situation_before_every_turn() {
  let dir = tempfile::tempdir().unwrap();
  let manifest = wrote(dir.path(), NOTE, None);

  fs::create_dir_all(dir.path().join("deploy")).unwrap();
  let old = HOLDER.replace(
    "situations = [\"a note to keep or find\"]",
    "recall_condition = \"a note to keep or find\"",
  );
  fs::write(dir.path().join("deploy/brain-holder.toml"), old).unwrap();

  let built = builtin::read(&manifest, "note").unwrap();

  assert_eq!(built.memories[0].situations, ["a note to keep or find"]);
  assert!(built.memories[0].always);
}

#[test]
fn a_built_in_is_declared_listed_and_withdrawn_with_its_app_settings() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let manifest = wrote(dir.path(), NOTE, None);
  let chain = service.chain();
  let said = &mut Vec::new();

  let built = builtin::declare(dir.path(), &chain, &manifest, "note", said).unwrap();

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

  builtin::withdraw(dir.path(), &chain, &builtin::name_of(&manifest).unwrap(), &mut Vec::new()).unwrap();

  assert!(builtin::list(dir.path()).is_empty(), "the record goes with the withdrawal");
  assert_eq!(service.kept()[2..].len(), 2, "both settings are asked of again");
}

#[test]
fn a_check_reads_a_manifest_where_it_stands_and_keeps_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let manifest = wrote(dir.path(), NOTE, None);

  assert!(!dir.path().join("tool-host").join("built-in").join("note.json").exists());
  builtin::read(&manifest, "note").unwrap();

  assert!(!dir.path().join("tool-host").exists(), "a check writes no record");
}

#[test]
fn standalone_mode_declares_and_withdraws_a_built_in_asking_nothing_and_console_mode_refuses_without_a_service()
 {
  let dir = tempfile::tempdir().unwrap();
  let manifest = wrote(dir.path(), NOTE, None);
  let unnamed = Chain::default();
  let standalone = Chain {
    mode: PlatformMode::Standalone,
    ..Chain::default()
  };

  assert!(
    builtin::declare(dir.path(), &unnamed, &manifest, "note", &mut Vec::new())
      .unwrap_err()
      .contains("no account service is named"),
    "a built-in with no account service before it in console mode declares nothing"
  );
  assert!(builtin::list(dir.path()).is_empty());

  let said = &mut Vec::new();

  builtin::declare(dir.path(), &standalone, &manifest, "note", said).unwrap();
  assert_eq!(
    builtin::list(dir.path()).len(),
    1,
    "standalone mode keeps the record, asking no account service"
  );
  assert!(
    said.iter().any(|line| line.ends_with("the setting app.note.on was not declared")),
    "{said:?}"
  );
  assert!(
    builtin::withdraw(dir.path(), &unnamed, "note", &mut Vec::new())
      .unwrap_err()
      .contains("no account service is named"),
    "console mode with no account service withdraws nothing"
  );
  assert_eq!(builtin::list(dir.path()).len(), 1);
  builtin::withdraw(dir.path(), &standalone, "note", &mut Vec::new()).unwrap();
  assert!(builtin::list(dir.path()).is_empty());
}

#[test]
fn a_built_in_keeps_the_moment_it_was_first_registered_and_lists_what_its_manifest_says_of_it() {
  let dir = tempfile::tempdir().unwrap();
  let standalone = Chain {
    mode: PlatformMode::Standalone,
    ..Chain::default()
  };
  let said = "category = \"files-documents\"\ndeveloper = \"Us\"\ndetails = \"Long.\"\nlinks = { website = \"https://example.com\" }\n\n[contributes]";
  let manifest = wrote(dir.path(), &NOTE.replace("\n[contributes]", said), None);
  let declare = || builtin::declare(dir.path(), &standalone, &manifest, "note", &mut Vec::new()).unwrap();

  declare();

  // A record kept before registrations were counted was registered when it was last declared.
  let file = dir.path().join("tool-host/built-in/note.json");
  let mut old: serde_json::Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();

  old.as_object_mut().unwrap().remove("registeredAt");
  old["declaredAt"] = serde_json::json!(1000);
  fs::write(&file, old.to_string()).unwrap();
  assert_eq!(builtin::list(dir.path())[0].registered_at, 1000);

  let built = declare();

  assert_eq!(built.registered_at, 1000);
  assert!(built.declared_at > 1000);
  assert_eq!(built.category.as_deref(), Some("files-documents"));
  assert_eq!(built.details["en"], "Long.");
  assert_eq!(built.links.website.as_deref(), Some("https://example.com"));
}
