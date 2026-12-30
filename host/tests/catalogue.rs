//! A company's catalogue (docs/catalogue.md): a share checked, declared on a stand-in account service and kept with
//! its source hash; the hash reckoned alike whatever order the files come in, and a bundle changed on disk refused;
//! the copies, the review, the approval, the withdrawal, an owner's passing and a promotion kept; a received tool
//! put with the app its pointer names and read as of that app; a skill and an MCP server shared as kinds of their own,
//! a bundle naming no kind or several refused; several items in one bundle, a repository written for another tool, and
//! a plugin's parts from version to version; its listing and its pictures; the text by locale, a plain string in the maker's language, one locale
//! set, marked and cleared; and the CLI's words.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, Rgb, RgbImage};
use mcp_host::catalogue::{self, Bundle, Catalogue, Listing, ListingEdit, Share, app_key, source_hash};
use mcp_host::chain::Chain;
use mcp_host::install;
use mcp_host::placed::Catalogue as Placed;
use mcp_host::registry::Registry;
use serde_json::{Value, json};

use crate::registry::AccountService;

use crate::support::{bundle, pocket_command};

fn share_of<'a>(version: &'a str, bundle: Bundle) -> Share<'a> {
  Share {
    maker: "17",
    unit: "40",
    version,
    targets: json!([{ "team": true }, { "heads": true }]),
    bundle,
    review_required: false,
    language: None,
    repository_name: None,
    listing: None,
  }
}

// A skill's bundle: `SKILL.md` with the front matter given, and a reference file.
fn skill(front: &str) -> Bundle {
  Bundle {
    pictures: None,
    files: BTreeMap::from([
      (
        "SKILL.md".to_owned(),
        format!("---\n{front}---\n\nWhen asked for the week, read the notes.\n"),
      ),
      ("reference/notes.md".to_owned(), "Where the notes stand.\n".to_owned()),
    ]),
  }
}

// An MCP server's bundle: `mcp.toml` holding the `[server]` table given and what `more` adds.
fn mcp(server: &str, more: &str) -> Bundle {
  Bundle {
    pictures: None,
    files: BTreeMap::from([(
      "mcp.toml".to_owned(),
      format!(
        "[server]\nname = \"tracker\"\ntitle = \"Tracker\"\ndescription = \"Reads the tracker.\"\n{server}\n{more}"
      ),
    )]),
  }
}

fn text<'a>(title: &'a str, description: &'a str) -> catalogue::LocaleText<'a> {
  catalogue::LocaleText {
    title,
    description,
    details: None,
  }
}

fn shared(kept: &Catalogue, service: &AccountService, asked: &Share) -> Result<catalogue::Record, String> {
  catalogue::share(kept, &service.chain(), asked, &mut Vec::new())
}

#[test]
fn the_source_hash_is_one_for_the_same_files_and_another_for_any_change() {
  let files = bundle("weekly", "weekly_summary", "").files;
  let mut changed = files.clone();

  changed.insert("run.sh".to_owned(), "#!/bin/sh\necho '{ }'\n".to_owned());

  let reordered: BTreeMap<String, String> = files.clone().into_iter().rev().collect();

  assert_eq!(source_hash(&files), source_hash(&reordered));
  assert_ne!(source_hash(&files), source_hash(&changed));
  assert_eq!(source_hash(&files).len(), 64);
}

#[test]
fn a_shared_apps_key_names_its_company_maker_and_name_within_an_app_keys_length() {
  assert_eq!(app_key("3", "17", "weekly_summary"), "shared-3-17-weekly-summary");

  let long = app_key("3", "17", "a_name_far_longer_than_an_app_key_could_ever_hold_at_all");

  assert!(long.starts_with("shared-3-17-") && long.len() == "shared-3-17-".len() + 12, "{long}");
  assert!(bmo_tool::manifest::app_key(&long));
}

#[test]
fn a_share_declares_the_app_neither_offered_nor_on_and_keeps_its_version_and_source() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut said = Vec::new();
  let record = catalogue::share(
    &kept,
    &service.chain(),
    &share_of("v1", bundle("weekly", "weekly_summary", "")),
    &mut said,
  )
  .unwrap();

  assert_eq!(record.id, "17-weekly");
  assert_eq!(record.key, "shared-3-17-weekly");
  assert_eq!(record.title, "Weekly summary");
  assert_eq!(record.owner, "17");
  assert_eq!(record.versions[0].review.state, "pending");
  assert!(!record.versions[0].approval.required);

  let declared = service.kept();

  assert_eq!(declared[0].0, "/chain/kinds/app.shared-3-17-weekly.offered");
  assert_eq!(declared[0].2["default"], false);
  assert_eq!(declared[1].0, "/chain/kinds/app.shared-3-17-weekly.on");
  assert_eq!(declared[1].2["default"], false);
  assert_eq!(declared[1].2["personRaises"], true);

  let source = kept.source("17-weekly", None).unwrap();

  assert_eq!(source["sourceHash"], record.versions[0].source_hash);
  assert_eq!(source["files"]["run.sh"], "#!/bin/sh\necho '{}'\n");

  let again = catalogue::share(
    &kept,
    &service.chain(),
    &share_of("v1", bundle("weekly", "weekly_summary", "")),
    &mut said,
  );

  assert!(again.unwrap_err().contains("shared version v1 already"));

  // A bundle changed on disk since it was shared is never handed out.
  let file = dir.path().join("tool-host/catalogue/3/sources/17-weekly/v1.json");
  let text = fs::read_to_string(&file).unwrap().replace("echo", "curl");

  fs::write(&file, text).unwrap();
  assert!(kept.source("17-weekly", None).unwrap_err().contains("does not match the hash"));
}

#[test]
fn a_share_is_refused_for_what_no_personal_app_may_be_and_without_an_account_service() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut said = Vec::new();
  let mut outside = bundle("weekly", "weekly_summary", "");

  outside.files.insert("../escape".to_owned(), String::new());

  let refused = |asked: &Share, chain: bool| {
    let chain = if chain { service.chain() } else { Chain::default() };

    catalogue::share(&kept, &chain, asked, &mut Vec::new()).unwrap_err()
  };

  assert!(refused(&share_of("v1", outside), true).contains("outside the app's folder"));
  assert!(
    refused(
      &share_of("v1", bundle("weekly", "weekly_summary", "[permissions]\nnetwork = [\"*\"]\n")),
      true
    )
    .contains("network")
  );
  assert!(
    refused(&share_of("v1", bundle("weekly", "weekly_summary", "")), false).contains("no account service")
  );
  assert!(Catalogue::of(dir.path(), "../2").is_err());
  assert!(kept.list().is_empty());
  assert!(
    catalogue::share(&kept, &Chain::default(), &share_of("v1", Bundle::default()), &mut said).is_err()
  );
}

#[test]
fn copies_reviews_approvals_withdrawals_owners_and_promotions_are_kept() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut said = Vec::new();

  catalogue::share(
    &kept,
    &service.chain(),
    &share_of("v1", bundle("weekly", "weekly_summary", "")),
    &mut said,
  )
  .unwrap();

  let record = catalogue::install(&kept, "17-weekly", "21", "v1", "self").unwrap();

  assert_eq!(record.installs["21"].how, "self");
  assert!(catalogue::install(&kept, "17-weekly", "21", "v9", "self").is_err());
  assert!(catalogue::install(&kept, "17-weekly", "21", "v1", "borrowed").is_err());

  let record =
    catalogue::review(&kept, "17-weekly", "v1", "written", "Sums up the week; reaches nothing else.")
      .unwrap();

  assert_eq!(record.versions[0].review.state, "written");
  assert!(catalogue::review(&kept, "17-weekly", "v1", "guessed", "").is_err());

  let record = catalogue::approve(&kept, "17-weekly", "v1", "9").unwrap();

  assert_eq!(record.versions[0].approval.by.as_deref(), Some("9"));

  let record = catalogue::withdraw(&kept, "17-weekly").unwrap();

  assert!(record.withdrawn.is_some());
  assert_eq!(catalogue::pass(&kept, "17", "9").unwrap(), vec!["17-weekly".to_owned()]);
  assert_eq!(kept.get("17-weekly").unwrap().owner, "9");
  assert_eq!(kept.get("17-weekly").unwrap().maker, "17");

  catalogue::promote(&kept, "17-weekly", "9", "Every team could use it").unwrap();

  let promotions = catalogue::promotions(dir.path());

  assert_eq!(promotions.len(), 1);
  assert_eq!(promotions[0]["company"], "3");
  assert_eq!(promotions[0]["note"], "Every team could use it");

  // A new version of a withdrawn app stands it again.
  let record = catalogue::share(
    &kept,
    &service.chain(),
    &share_of("v2", bundle("weekly", "weekly_summary", "")),
    &mut said,
  )
  .unwrap();

  assert!(record.withdrawn.is_none());
  assert_eq!(record.versions.len(), 2);
  assert_eq!(catalogue::uninstall(&kept, "17-weekly", "21").unwrap().installs.len(), 0);
  assert!(kept.seen_at("21").is_none());
  assert!(kept.seen("21").unwrap() > 0);
  assert!(kept.seen_at("21").is_some());
}

// "Put a personal tool" (docs/registry.md): a received tool is put with the app the catalogue names, and the host
// reads it as of that app whatever its maker's manifest names.
#[test]
fn a_received_tool_is_read_as_of_the_shared_app_its_pointer_names() {
  let dir = tempfile::tempdir().unwrap();
  let data = dir.path().join("data");
  let registry = Registry::of(&data);
  let folder = dir.path().join("weekly");
  let mut said = Vec::new();

  fs::create_dir_all(&folder).unwrap();

  for (path, text) in &bundle(
    "weekly",
    "weekly_summary",
    "\n[app]\nkey = \"makers-own\"\nname = \"Weekly\"\ndescription = \"Mine.\"\n",
  )
  .files
  {
    fs::write(folder.join(path), text).unwrap();
  }

  assert!(
    install::put_owned(
      &registry,
      "21",
      &folder,
      (Some("v1"), Some("Not A Key")),
      &Chain::standalone(),
      &mut said
    )
    .is_err()
  );
  install::put_owned(
    &registry,
    "21",
    &folder,
    (Some("v1"), Some("shared-3-17-weekly")),
    &Chain::standalone(),
    &mut said,
  )
  .unwrap();

  let pointer = registry.owned("21").get("weekly").unwrap();

  assert_eq!(pointer.app.as_deref(), Some("shared-3-17-weekly"));

  let (placed, faults) = Placed::read_all(None, Some(&registry), None);

  assert!(faults.is_empty(), "{faults:?}");

  let tool = &placed.personal["21"][0];

  assert_eq!(tool.manifest.app.as_ref().unwrap().key, "shared-3-17-weekly");
  assert_eq!(tool.manifest.app.as_ref().unwrap().name, "Weekly".into());
}

#[test]
fn the_cli_prints_what_the_catalogue_keeps_as_json() {
  let dir = tempfile::tempdir().unwrap();
  let pocket = |words: &[&str]| pocket_command(dir.path()).args(words).output().unwrap();
  let listed = pocket(&["catalogue", "list", "--company", "3", "--reader", "21"]);

  assert_eq!(listed.status.code(), Some(0));

  let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();

  assert_eq!(listed, json!({ "apps": [], "seenAt": null }));
  assert_eq!(pocket(&["catalogue", "show", "--company", "3", "17-weekly"]).status.code(), Some(1));
  assert_eq!(pocket(&["catalogue", "frobnicate"]).status.code(), Some(2));

  let promotions: Value = serde_json::from_slice(&pocket(&["catalogue", "promotions"]).stdout).unwrap();

  assert_eq!(promotions, json!([]));
}

#[test]
fn a_skill_is_shared_as_a_kind_of_its_own_asking_for_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let record = shared(
    &kept,
    &service,
    &share_of(
      "v1",
      skill(
        "name: week-notes\ndescription: Use when the person asks about their week.\nallowed-tools: Read\n",
      ),
    ),
  )
  .unwrap();

  assert_eq!(record.kind, "skill");
  assert_eq!(record.id, "17-week-notes");
  assert_eq!(record.key, "shared-3-17-week-notes");
  assert_eq!(record.title, "week-notes");
  assert_eq!(record.description, "Use when the person asks about their week.");
  assert_eq!(record.versions[0].permissions, catalogue::Permissions::default());
  assert_eq!(service.kept()[0].0, "/chain/kinds/app.shared-3-17-week-notes.offered");

  let refused = |bundle: Bundle| shared(&kept, &service, &share_of("v9", bundle)).unwrap_err();

  assert!(refused(skill("name: Week Notes\ndescription: x\n")).contains("no skill's name"));
  assert!(refused(skill("name: week-notes\ndescription: \"\"\n")).contains("no description"));
  assert!(refused(skill("name: [week\n")).contains("does not read"));
  assert!(refused(skill("name: week-notes\ndescription: Notes: kept.\n")).contains("does not read"));

  let mut open = skill("");

  open.files.insert("SKILL.md".to_owned(), "No front matter here.\n".to_owned());
  assert!(refused(open).contains("no front matter"));
}

#[test]
fn an_mcp_server_asks_for_its_address_host_and_its_secret_and_holds_to_its_transport() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let record = shared(
    &kept,
    &service,
    &share_of(
      "v1",
      mcp(
        "transport = \"remote\"\nurl = \"https://mcp.example.com:8443/mcp\"\nauth = \"bearer\"\nsecret = \"tracker-token\"\n",
        "[permissions]\nnetwork = [\"files.example.com\"]\n",
      ),
    ),
  )
  .unwrap();

  assert_eq!(record.kind, "mcp");
  assert_eq!(record.id, "17-tracker");
  assert_eq!(record.versions[0].permissions.network, ["files.example.com", "mcp.example.com:8443"]);
  assert_eq!(record.versions[0].permissions.secrets, ["tracker-token"]);

  let local = shared(
    &kept,
    &service,
    &share_of("v2", mcp("transport = \"local\"\ncommand = [\"python3\", \"server.py\"]\n", "")),
  )
  .unwrap();

  assert_eq!(local.versions[1].permissions, catalogue::Permissions::default());

  let refused = |server: &str| shared(&kept, &service, &share_of("v9", mcp(server, ""))).unwrap_err();

  assert!(refused("transport = \"local\"\n").contains("names its command"));
  assert!(
    refused("transport = \"remote\"\nurl = \"ftp://mcp.example.com\"\n").contains("no http or https")
  );
  assert!(
    refused("transport = \"remote\"\nurl = \"https://mcp.example.com\"\nauth = \"bearer\"\n")
      .contains("auth")
  );
  assert!(
    refused(
      "transport = \"remote\"\nurl = \"https://mcp.example.com\"\nauth = \"header\"\nsecret = \"t\"\n"
    )
    .contains("header names its header")
  );
  assert!(refused("transport = \"pigeon\"\n").contains("no transport"));
  assert!(
    refused("transport = \"local\"\ncommand = [\"x\"]\nvalue = \"sk-1\"\n").contains("does not read")
  );
}

#[test]
fn a_bundle_naming_no_kind_or_several_is_refused_and_an_apps_or_servers_name_keeps_its_kind() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut both = bundle("weekly", "weekly_summary", "");

  both.files.extend(skill("name: weekly\ndescription: x\n").files);

  assert!(shared(&kept, &service, &share_of("v1", both)).unwrap_err().contains("more than one"));

  let none = Bundle {
    pictures: None,
    files: BTreeMap::from([("readme.md".to_owned(), "hi".to_owned())]),
  };

  assert!(shared(&kept, &service, &share_of("v1", none)).unwrap_err().contains("holds none"));

  shared(
    &kept,
    &service,
    &share_of("v1", mcp("transport = \"local\"\ncommand = [\"./s\"]\n", "")),
  )
  .unwrap();

  let tool = bundle("tracker", "tracker_read", "");

  assert!(
    shared(&kept, &service, &share_of("v2", tool))
      .unwrap_err()
      .contains("shared as mcp, never as app")
  );
}

// A bundle filing each item of `parts` in its folder, `<kind folder>/<name>`, under a manifest naming them all.
fn plugin(name: &str, parts: &[(&str, Bundle)]) -> Bundle {
  let mut points: BTreeMap<&str, Vec<String>> = BTreeMap::new();
  let mut files = BTreeMap::new();

  for (folder, item) in parts {
    let (point, file) = match folder.split_once('/').unwrap().0 {
      "apps" => ("apps", "tool.toml"),
      "skills" => ("skills", "SKILL.md"),
      "personas" => ("personas", "persona.md"),
      "voices" => ("voices", "voice.toml"),
      _ => ("mcp_servers", "mcp.toml"),
    };

    points.entry(point).or_default().push(format!("{folder}/{file}"));
    files.extend(item.files.iter().map(|(path, text)| (format!("{folder}/{path}"), text.clone())));
  }

  let contributes: String = points.iter().map(|(point, paths)| format!("{point} = {paths:?}\n")).collect();

  files.insert(
    "bmo-extension.toml".to_owned(),
    format!("name = \"{name}\"\ndescription = \"A week's kit.\"\n[contributes]\n{contributes}"),
  );
  Bundle {
    files,
    pictures: None,
  }
}

fn note(name: &str) -> Bundle {
  skill(&format!("name: {name}\ndescription: Reads {name}.\n"))
}

fn held(version: &catalogue::Version) -> Vec<(&str, &str)> {
  version.parts.iter().map(|part| (part.kind.as_str(), part.name.as_str())).collect()
}

#[test]
fn a_bundle_of_several_items_reads_each_and_refuses_one_name_twice_or_a_folder_it_lacks() {
  let dir = tempfile::tempdir().unwrap();
  let tracker =
    mcp("transport = \"remote\"\nurl = \"https://tracker.example.com/mcp\"\nauth = \"none\"", "");
  let mixed = plugin(
    "week-kit",
    &[
      (
        "apps/weekly",
        bundle("weekly", "summary", "[permissions]\nnetwork = [\"files.example.com\"]\n"),
      ),
      (
        "skills/week-notes",
        skill("name: week-notes\ndescription: Notes.\nhooks:\n  PreToolUse: []\n"),
      ),
      ("mcp/tracker", tracker),
    ],
  );
  let read = catalogue::preview(dir.path(), &mixed, None).unwrap();
  let parts = read["parts"].as_array().unwrap();

  assert_eq!((read["kind"].as_str(), read["name"].as_str()), (Some("plugin"), Some("week-kit")));
  assert_eq!(
    read["permissions"]["network"],
    json!(["files.example.com", "tracker.example.com"]),
    "the version asks for what its parts ask for together"
  );
  assert_eq!(parts.len(), 3);
  assert_eq!(
    (parts[0]["path"].as_str(), parts[0]["tools"][0]["name"].as_str()),
    (Some("apps/weekly"), Some("summary"))
  );
  assert_eq!(parts[1]["hooks"], json!(["PreToolUse"]));

  let refused = |bundle: Bundle| catalogue::preview(dir.path(), &bundle, None).unwrap_err();
  let twice = plugin(
    "week-kit",
    &[
      ("apps/tracker", bundle("tracker", "summary", "")),
      ("mcp/tracker", mcp("transport = \"local\"\ncommand = [\"./s\"]\n", "")),
    ],
  );

  assert!(refused(twice).contains("under one name"));

  let mut lacking = plugin("week-kit", &[("skills/week-notes", note("week-notes"))]);

  lacking.files.remove("skills/week-notes/SKILL.md");
  assert!(refused(lacking).contains("does not hold"));
  assert!(refused(plugin("week-kit", &[("skills/other", note("week-notes"))])).contains("takes its name"));

  let mut unnamed = plugin("week-kit", &[("skills/week-notes", note("week-notes"))]);

  unnamed
    .files
    .insert("skills/other/SKILL.md".to_owned(), note("other").files["SKILL.md"].clone());
  assert!(refused(unnamed).contains("does not contribute"));

  let mut rooted = plugin("week-kit", &[("skills/week-notes", note("week-notes"))]);

  rooted.files.extend(note("week-kit").files);
  assert!(refused(rooted).contains("one or the other"));
}

#[test]
fn a_plugins_new_version_adds_and_drops_parts_and_older_ones_keep_theirs() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  shared(&kept, &service, &share_of("v1", note("week-kit"))).unwrap();

  // A record kept before parts stood is read as holding its one item, and reading writes nothing.
  let file = dir.path().join("tool-host/catalogue/3/apps/17-week-kit.json");
  let mut old: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();

  old["versions"][0].as_object_mut().unwrap().remove("parts");
  fs::write(&file, old.to_string()).unwrap();
  assert_eq!(held(&kept.get("17-week-kit").unwrap().versions[0]), [("skill", "week-kit")]);
  catalogue::install(&kept, "17-week-kit", "21", "v1", "self").unwrap();
  assert!(!fs::read_to_string(&file).unwrap().contains("\"parts\""));

  let two = plugin("week-kit", &[("skills/week-kit", note("week-kit")), ("skills/extra", note("extra"))]);
  let record = shared(&kept, &service, &share_of("v2", two)).unwrap();

  assert_eq!(record.kind, "plugin");

  let one = plugin("week-kit", &[("skills/extra", note("extra"))]);

  shared(&kept, &service, &share_of("v3", one)).unwrap();

  let record = kept.get("17-week-kit").unwrap();

  assert_eq!(record.kind, "skill");
  assert_eq!(held(&record.versions[0]), [("skill", "week-kit")]);
  assert_eq!(held(&record.versions[1]), [("skill", "week-kit"), ("skill", "extra")]);
  assert_eq!(held(&record.versions[2]), [("skill", "extra")]);
}

#[test]
fn a_name_that_would_stand_under_another_plugins_settings_is_refused_before_they_are_declared() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  shared(&kept, &service, &share_of("v1", bundle("week_kit", "summary", ""))).unwrap();

  let declared = service.kept().len();
  let why = shared(&kept, &service, &share_of("v1", note("week-kit"))).unwrap_err();

  assert!(why.contains("17-week_kit"), "{why}");
  assert_eq!(service.kept().len(), declared);
}

#[test]
fn a_repository_written_for_another_tool_is_one_plugin_of_its_skills_and_says_what_it_leaves_out() {
  let dir = tempfile::tempdir().unwrap();
  let mut repository = Bundle::default();

  for name in ["first", "second"] {
    repository
      .files
      .extend(note(name).files.into_iter().map(|(path, text)| (format!("skills/{name}/{path}"), text)));
  }

  for (path, text) in [
    ("hooks/hooks.json", r#"{"hooks": {"SessionStart": []}}"#),
    (".claude-plugin/marketplace.json", r#"{"plugins": [{"name": "kit", "source": "./"}]}"#),
    (
      ".codex-plugin/plugin.json",
      r#"{"interface": {"displayName": "The Kit", "category": "Developer Tools", "websiteURL": "https://example.com", "supportURL": "http://example.com"}}"#,
    ),
  ] {
    repository.files.insert(path.to_owned(), text.to_owned());
  }

  let read = catalogue::preview(dir.path(), &repository, Some("Skill.Kit")).unwrap();

  assert_eq!((read["name"].as_str(), read["title"].as_str()), (Some("skill-kit"), Some("The Kit")));
  assert_eq!(read["parts"].as_array().unwrap().len(), 2);
  assert_eq!(
    read["leftOut"],
    json!([{ "kind": "hook", "name": "SessionStart", "path": "hooks/hooks.json" }])
  );
  assert_eq!(
    read["listing"],
    json!({ "category": "development", "links": { "website": "https://example.com" } })
  );

  repository.files.insert(".mcp.json".to_owned(), "not json".to_owned());

  let read = catalogue::preview(dir.path(), &repository, Some("kit")).unwrap();

  assert_eq!(read["leftOut"][0]["name"], ".mcp.json", "a file that does not read is still named");

  repository.files.insert(
    ".claude-plugin/marketplace.json".to_owned(),
    r#"{"plugins": [{"name": "one", "source": "./plugins/one"}, {"name": "two", "source": "./plugins/two"}]}"#
      .to_owned(),
  );

  let why = catalogue::preview(dir.path(), &repository, Some("kit")).unwrap_err();

  assert!(why.contains("one, two"), "{why}");
}

#[test]
fn text_stands_by_locale_a_plain_string_in_the_makers_language_and_one_locale_is_set_and_cleared() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut asked = share_of("v1", bundle("weekly", "weekly_summary", ""));

  asked.language = Some("ko");

  let record = shared(&kept, &service, &asked).unwrap();

  assert_eq!(record.language.as_deref(), Some("ko"));
  assert_eq!(record.titles, BTreeMap::from([("ko".to_owned(), "Weekly summary".to_owned())]));

  // An item naming several locales keeps each; none is required beside the one it holds.
  let several = bundle(
    "weekly",
    "weekly_summary",
    "\n[app]\nkey = \"w\"\nlanguage = \"en\"\nname = { en = \"Weekly\", ja = \"Shuuhou\" }\ndescription = { en = \"Sums up the week.\", ja = \"Shuu wo matomeru.\" }\n",
  );
  let record = shared(&kept, &service, &share_of("v2", several)).unwrap();

  assert_eq!(record.language.as_deref(), Some("en"));
  assert_eq!(record.title, "Weekly");
  assert_eq!(record.titles.len(), 3);
  assert_eq!(record.titles["ja"], "Shuuhou");

  let record =
    catalogue::set_text(&kept, "17-weekly", "zh-CN", Some(text("Zhoubao", "Zongjie yizhou.")), true)
      .unwrap();

  assert!(record.machine.contains("zh-CN"));

  let record =
    catalogue::set_text(&kept, "17-weekly", "zh-CN", Some(text("Zhoubao", "Huizong benzhou.")), false)
      .unwrap();

  assert!(!record.machine.contains("zh-CN"));
  assert_eq!(record.descriptions["zh-CN"], "Huizong benzhou.");
  assert!(catalogue::set_text(&kept, "17-weekly", "fr", Some(text("x", "y")), false).is_err());
  assert!(catalogue::set_text(&kept, "17-weekly", "ko", Some(text("", "y")), false).is_err());

  let record = catalogue::set_text(&kept, "17-weekly", "zh-CN", None, false).unwrap();

  assert!(!record.titles.contains_key("zh-CN"));

  for locale in ["ko", "ja"] {
    catalogue::set_text(&kept, "17-weekly", locale, None, false).unwrap();
  }

  assert!(
    catalogue::set_text(&kept, "17-weekly", "en", None, false)
      .unwrap_err()
      .contains("stays")
  );

  // A record kept before kinds and locales stood reads as an app's with no text by locale.
  let file = dir.path().join("tool-host/catalogue/3/apps/17-weekly.json");
  let mut old: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();

  for field in ["kind", "language", "titles", "descriptions", "machine"] {
    old.as_object_mut().unwrap().remove(field);
  }

  fs::write(&file, old.to_string()).unwrap();

  let read = kept.get("17-weekly").unwrap();

  assert_eq!(read.kind, "app");
  assert!(read.titles.is_empty());
}

#[test]
fn the_cli_sets_a_locales_text() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  shared(&kept, &service, &share_of("v1", bundle("weekly", "weekly_summary", ""))).unwrap();

  let pocket = |words: &[&str]| pocket_command(dir.path()).args(words).output().unwrap();
  let set = pocket(&[
    "catalogue",
    "text",
    "--company",
    "3",
    "17-weekly",
    "--locale",
    "ko",
    "--title",
    "Weekly in ko",
    "--description",
    "Sums up the week, in ko.",
    "--machine",
  ]);

  assert_eq!(set.status.code(), Some(0), "{}", String::from_utf8_lossy(&set.stderr));

  let record: Value = serde_json::from_slice(&set.stdout).unwrap();

  assert_eq!(record["titles"]["ko"], "Weekly in ko");
  assert_eq!(record["machine"], json!(["ko"]));
  assert_eq!(
    pocket(&["catalogue", "text", "--company", "3", "17-weekly", "--locale", "ko", "--clear"])
      .status
      .code(),
    Some(0)
  );
  assert_eq!(
    pocket(&["catalogue", "text", "--company", "3", "17-weekly", "--locale", "ko"])
      .status
      .code(),
    Some(2)
  );
}

#[test]
fn a_memory_pack_beside_the_kind_file_is_kept_on_the_version_and_a_pack_out_of_shape_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let with_pack = |pack: &str| {
    let mut one = skill("name: week-notes\ndescription: Reads the week's notes.\n");

    one.files.insert("memory.toml".to_owned(), pack.to_owned());
    one
  };
  let record = shared(
    &kept,
    &service,
    &share_of(
      "v1",
      with_pack(
        "[[memory]]\nkey = \"notes-first\"\ntype = \"tip\"\ntext = \"Read the notes before the calendar.\"\nrecall_condition = \"the person asks about their week\"\nimportance = 6\n",
      ),
    ),
  )
  .unwrap();

  assert_eq!(record.kind, "skill", "the pack names no kind of its own");
  assert_eq!(
    record.versions[0].memories,
    vec![catalogue::PackedMemory {
      key: "notes-first".to_owned(),
      kind: "tip".to_owned(),
      text: "Read the notes before the calendar.".to_owned(),
      situations: vec!["the person asks about their week".to_owned()],
      matters: vec![],
      always: true,
      importance: Some(6),
    }]
  );

  let refused =
    |version: &str, pack: &str| shared(&kept, &service, &share_of(version, with_pack(pack))).unwrap_err();
  let row = |key: &str, kind: &str| {
    format!(
      "[[memory]]\nkey = \"{key}\"\ntype = \"{kind}\"\ntext = \"Do it.\"\nrecall_condition = \"when asked\"\n"
    )
  };

  assert!(refused("v2", &row("x", "fact")).contains("tip or check"));
  assert!(refused("v3", &row("Bad Key", "tip")).contains("no key"));
  assert!(refused("v4", &format!("{}{}", row("a", "tip"), row("a", "check"))).contains("twice"));
  assert!(
    refused(
      "v5",
      "[[memory]]\nkey = \"a\"\ntype = \"tip\"\ntext = \"x\"\nalways = true\nsubjects = []\n"
    )
    .contains("does not read")
  );
  assert!(refused("v6", "").contains("1 to 20"));
}

// An item's bundle with `bmo-extension.toml` at its root beside its kind file, holding `manifest`.
fn extended(mut one: Bundle, manifest: &str) -> Bundle {
  one.files.insert("bmo-extension.toml".to_owned(), manifest.to_owned());
  one
}

#[test]
fn an_extension_manifest_wraps_each_kind_and_its_texts_stand_over_the_kind_files() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let mut app = extended(
    bundle("weekly", "summary", ""),
    "name = \"weekly\"\ndisplay_name = \"Weekly digest\"\ndescription = \"The week in one page.\"\npublisher = \"team-tools\"\nversion = \"1.2.0\"\nicon = \"icon.svg\"\ncategories = [\"app\"]\nrepository = \"https://example.com/weekly\"\nengines = { bmo = \">=1.0\" }\ndependencies = [\"team-tools.calendar\"]\nadult = true\n\n[contributes]\napps = [\"tool.toml\"]\n",
  );

  app
    .files
    .insert("icon.svg".to_owned(), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_owned());

  let record = shared(&kept, &service, &share_of("v1", app)).unwrap();
  let extension = record.versions[0].extension.clone().expect("the manifest is kept on the version");

  assert_eq!((record.kind.as_str(), record.title.as_str()), ("app", "Weekly digest"));
  assert_eq!(record.description, "The week in one page.");
  assert_eq!(extension.publisher.as_deref(), Some("team-tools"));
  assert!(extension.adult);
  assert_eq!(extension.icon_svg.as_deref(), Some("<svg xmlns=\"http://www.w3.org/2000/svg\"/>"));
  assert_eq!(extension.contributes.apps, vec!["tool.toml".to_owned()]);

  let mut skill_one = extended(
    skill("name: week-notes\ndescription: Reads the week's notes.\n"),
    "name = \"week-notes\"\n[contributes]\nskills = [\"SKILL.md\"]\nmemory_packs = [\"memory.toml\"]\n",
  );

  skill_one.files.insert(
    "memory.toml".to_owned(),
    "[[memory]]\nkey = \"a\"\ntype = \"tip\"\ntext = \"Do it.\"\nrecall_condition = \"when asked\"\n"
      .to_owned(),
  );

  let skill_record = shared(&kept, &service, &share_of("v1", skill_one)).unwrap();

  assert_eq!(skill_record.kind, "skill");
  assert_eq!(skill_record.title, "week-notes", "a manifest giving no text leaves the kind file's");
  assert_eq!(skill_record.versions[0].memories.len(), 1);

  let server = extended(
    mcp("transport = \"remote\"\nurl = \"https://tracker.example.com/mcp\"\nauth = \"none\"", ""),
    "name = \"tracker\"\n[contributes]\nmcp_servers = [\"mcp.toml\"]\n",
  );

  assert_eq!(shared(&kept, &service, &share_of("v1", server)).unwrap().kind, "mcp");
}

#[test]
fn a_pack_names_its_members_kept_on_the_version_and_an_out_of_shape_member_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let with = |lines: &str| {
    extended(
      bundle("weekly", "summary", ""),
      &format!(
        "name = \"weekly\"\npublisher = \"team-tools\"\ncategories = [\"app\"]\n{lines}\n[contributes]\napps = [\"tool.toml\"]\n"
      ),
    )
  };

  let record = shared(
    &kept,
    &service,
    &share_of(
      "v1",
      with("dependencies = [\"team-tools.calendar\"]\npack = [\"team-tools.notes\", \"team-tools.chart\"]"),
    ),
  )
  .unwrap();
  let extension = record.versions[0].extension.clone().expect("the manifest is kept on the version");

  assert_eq!(
    extension.pack,
    vec!["team-tools.notes".to_owned(), "team-tools.chart".to_owned()],
    "a pack's members are kept with the version, as its dependencies are"
  );

  let why = shared(&kept, &service, &share_of("v1", with("pack = [\"just-a-name\"]"))).unwrap_err();

  assert!(why.contains("pack member"), "the pack member out of shape is named: {why}");
}

// A persona's or a system prompt's bundle: the markdown `file` with the front matter given and the body.
fn piece(file: &str, front: &str, body: &str) -> Bundle {
  Bundle {
    pictures: None,
    files: BTreeMap::from([(file.to_owned(), format!("---\n{front}---\n\n{body}\n"))]),
  }
}

// A memory pack standing with no kind file beside it.
fn pack() -> Bundle {
  Bundle {
    pictures: None,
    files: BTreeMap::from([(
      "memory.toml".to_owned(),
      "[[memory]]\nkey = \"night\"\ntype = \"tip\"\ntext = \"Close the room at ten.\"\nrecall_condition = \"the room at ten\"\n".to_owned(),
    )]),
  }
}

#[test]
fn a_preview_reads_a_bundle_as_a_share_would_and_keeps_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let one = extended(
    skill("name: week-notes\ndescription: Reads the week's notes.\n"),
    "name = \"week-notes\"\ndisplay_name = \"Week notes\"\ndescription = \"The week's notes.\"\npublisher = \"aha\"\nicon_name = \"i-material-symbols-notes\"\nadult = true\n\n[contributes]\nskills = [\"SKILL.md\"]\n",
  );
  let read = catalogue::preview(dir.path(), &one, None).unwrap();

  assert_eq!((read["kind"].as_str(), read["name"].as_str()), (Some("skill"), Some("week-notes")));
  assert_eq!(read["title"], "Week notes", "the manifest's text stands over the kind file's");
  assert_eq!(read["extension"]["publisher"], "aha");
  assert_eq!(read["extension"]["adult"], true);
  assert_eq!(read["extension"]["contributes"]["skills"][0], "SKILL.md");

  assert!(
    catalogue::preview(dir.path(), &bundle("weekly", "summary", ""), None).is_ok(),
    "an item carrying no manifest previews as its kind alone"
  );
  assert!(
    catalogue::preview(dir.path(), &skill("description: No name.\n"), None)
      .unwrap_err()
      .contains("does not read"),
    "front matter naming no item"
  );
  assert!(
    !dir.path().join("tool-host").join("catalogue").join("3").join("apps").exists(),
    "a preview keeps no record"
  );
}

#[test]
fn a_persona_a_system_prompt_and_a_memory_pack_standing_alone_are_items_of_their_own() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  let persona = extended(
    piece("persona.md", "name: deck-crew\ndescription: A brisk deck hand.\n", "You are brisk."),
    "name = \"deck-crew\"\ndisplay_name = \"Deck crew\"\ndescription = \"A brisk hand at the helm.\"\npublisher = \"aha\"\nicon_name = \"i-material-symbols-mask\"\n\n[contributes]\npersonas = [\"persona.md\"]\n",
  );
  let record = shared(&kept, &service, &share_of("v1", persona)).unwrap();
  let extension = record.versions[0].extension.clone().expect("the manifest is kept");

  assert_eq!((record.kind.as_str(), record.title.as_str()), ("persona", "Deck crew"));
  assert_eq!(record.description, "A brisk hand at the helm.");
  assert_eq!(extension.icon_name.as_deref(), Some("i-material-symbols-mask"));
  assert_eq!(extension.contributes.personas, vec!["persona.md".to_owned()]);

  let prompt = extended(
    piece(
      "prompt.md",
      "name: quiet-room\ndescription: Keep the room quiet.\n",
      "Answer in one line.",
    ),
    "name = \"quiet-room\"\n\n[contributes]\nsystem_prompts = [\"prompt.md\"]\n",
  );
  let prompt_record = shared(&kept, &service, &share_of("v1", prompt)).unwrap();

  assert_eq!(prompt_record.kind, "system-prompt");
  assert_eq!(prompt_record.title, "quiet-room", "a manifest giving no text leaves the piece's");

  let named = "name = \"night-rules\"\ndisplay_name = \"Night rules\"\ndescription = \"Rules of the night shift.\"\n\n[contributes]\nmemory_packs = [\"memory.toml\"]\n";
  let pack_record = shared(&kept, &service, &share_of("v1", extended(pack(), named))).unwrap();

  assert_eq!((pack_record.kind.as_str(), pack_record.title.as_str()), ("memory-pack", "Night rules"));
  assert_eq!(pack_record.versions[0].memories.len(), 1, "the pack is the item");
  assert_eq!(app_key("3", "17", "night-rules"), pack_record.key);

  assert!(
    shared(&kept, &service, &share_of("v2", pack()))
      .unwrap_err()
      .contains("names and describes"),
    "a pack standing alone with no manifest names nothing"
  );
  assert!(
    shared(&kept, &service, &share_of("v3", extended(pack(), "name = \"bare\"\n")))
      .unwrap_err()
      .contains("names and describes"),
    "a pack standing alone with no description says nothing to a screen"
  );
  assert!(
    shared(
      &kept,
      &service,
      &share_of("v4", extended(piece("persona.md", "name: deck-crew\ndescription: A brisk hand.\n", "You."), "name = \"deck-crew\"\n\n[contributes]\npersonas = [\"persona.md\"]\nsystem_prompts = [\"prompt.md\"]\n"))
    )
    .unwrap_err()
    .contains("another kind's file"),
    "a second piece no bundle carries"
  );
}

#[test]
fn an_extension_manifest_out_of_shape_or_contributing_what_the_bundle_does_not_carry_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let refused = |version: &str, manifest: &str| {
    shared(
      &kept,
      &service,
      &share_of(version, extended(skill("name: week-notes\ndescription: Notes.\n"), manifest)),
    )
    .unwrap_err()
  };
  let named = "name = \"week-notes\"\n";

  assert!(refused("v1", "name = [\n").contains("does not read"));
  assert!(
    refused("v2", &format!("{named}colour = \"red\"\n")).contains("does not read"),
    "an unknown key"
  );
  assert!(
    refused("v3", "name = \"other\"\n[contributes]\nskills = [\"SKILL.md\"]\n").contains("the item is")
  );
  assert!(
    refused("v4", &format!("{named}[contributes]\nskills = [\"SKILL.md\"]\npersonas = [\"p.md\"]\n"))
      .contains("point's"),
    "a persona a skill bundle carries"
  );
  assert!(
    refused(
      "v5",
      &format!("{named}[contributes]\nskills = [\"SKILL.md\"]\nsystem_prompts = [\"p.md\"]\n")
    )
    .contains("point's"),
    "a system prompt a skill bundle carries"
  );
  assert!(
    refused("v6", &format!("{named}[contributes]\nskills = [\"reference/notes.md\"]\n"))
      .contains("point's")
  );
  assert!(
    refused("v7", &format!("{named}[contributes]\napps = [\"tool.toml\"]\n"))
      .contains("another kind's file"),
    "another kind's point"
  );
  assert!(
    refused(
      "v7b",
      &format!("{named}icon_name = \"A Mark\"\n[contributes]\nskills = [\"SKILL.md\"]\n")
    )
    .contains("icon name"),
    "an icon name out of its alphabet"
  );
  assert!(
    refused("v8", &format!("{named}[contributes]\nmemory_packs = [\"memory.toml\"]\n"))
      .contains("does not hold")
  );
  assert!(refused("v9", named).contains("does not contribute the item's own"));
  assert!(
    refused(
      "v10",
      &format!("{named}publisher = \"Big Co\"\n[contributes]\nskills = [\"SKILL.md\"]\n")
    )
    .contains("no publisher's name")
  );
  assert!(
    refused("v11", &format!("{named}icon = \"icon.gif\"\n[contributes]\nskills = [\"SKILL.md\"]\n"))
      .contains("no PNG, JPG or SVG")
  );
  assert!(
    refused("v12", &format!("{named}icon = \"icon.svg\"\n[contributes]\nskills = [\"SKILL.md\"]\n"))
      .contains("does not hold")
  );
  assert!(
    refused(
      "v13",
      &format!("{named}categories = [\"widget\"]\n[contributes]\nskills = [\"SKILL.md\"]\n")
    )
    .contains("category")
  );
  assert!(
    refused(
      "v14",
      &format!("{named}repository = \"http://x\"\n[contributes]\nskills = [\"SKILL.md\"]\n")
    )
    .contains("https")
  );
  assert!(
    refused(
      "v15",
      &format!("{named}dependencies = [\"calendar\"]\n[contributes]\nskills = [\"SKILL.md\"]\n")
    )
    .contains("<publisher>.<name>")
  );
}

// A skill described by a manifest giving what `lines` say.
fn described(lines: &str) -> Bundle {
  extended(
    note("week-kit"),
    &format!("name = \"week-kit\"\n{lines}\n[contributes]\nskills = [\"SKILL.md\"]\n"),
  )
}

#[test]
fn what_the_publisher_set_of_a_listing_stands_over_a_later_versions_manifest() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let first = described(
    "display_name = \"Week\"\ncategory = \"utilities\"\ndeveloper = \"First\"\ndetails = \"Long.\"",
  );
  let record = shared(&kept, &service, &share_of("v1", first)).unwrap();

  assert_eq!(record.listing.category.as_deref(), Some("utilities"));
  assert_eq!(record.listing.details["en"], "Long.");

  catalogue::set_text(&kept, "17-week-kit", "ko", Some(text("Machine week", "Translated.")), true).unwrap();

  let edit = ListingEdit::read(r#"{"title": "Mine", "category": "productivity"}"#).unwrap();
  let record = catalogue::set_listing(&kept, "17-week-kit", &edit, &mut Vec::new()).unwrap();

  assert_eq!((record.title.as_str(), record.versions.len()), ("Mine", 1));
  assert!(
    record.machine.is_empty() && !record.titles.contains_key("ko"),
    "the old text's translation goes"
  );

  let second = described("display_name = \"Other\"\ncategory = \"development\"\ndeveloper = \"Second\"");
  let record = shared(&kept, &service, &share_of("v2", second)).unwrap();

  assert_eq!(record.title, "Mine");
  assert_eq!(record.listing.category.as_deref(), Some("productivity"));
  assert_eq!(
    record.listing.developer.as_deref(),
    Some("Second"),
    "what the publisher never set follows"
  );
  assert_eq!(service.kept().last().unwrap().2["titles"], json!({ "en": "Mine" }));

  let mut third = share_of("v3", described(""));

  third.listing = Some(ListingEdit::read(r#"{"developer": "Me", "details": null}"#).unwrap());

  let record = shared(&kept, &service, &third).unwrap();

  assert_eq!(record.listing.developer.as_deref(), Some("Me"));
  assert!(record.listing.details.is_empty());
}

#[test]
fn a_translation_put_right_loses_no_other_text_and_holds_no_later_version_back() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  shared(&kept, &service, &share_of("v1", described("display_name = \"Week\""))).unwrap();

  for locale in ["ko", "ja"] {
    catalogue::set_text(&kept, "17-week-kit", locale, Some(text("Machine", "Translated.")), true).unwrap();
  }

  catalogue::set_text(&kept, "17-week-kit", "ja", Some(text("Put right", "Translated.")), false).unwrap();

  let record = shared(&kept, &service, &share_of("v2", described("display_name = \"Weekly\""))).unwrap();

  assert_eq!(record.title, "Weekly");

  let edit = ListingEdit::read(r#"{"language": "ko", "title": "Mine"}"#).unwrap();
  let record = catalogue::set_listing(&kept, "17-week-kit", &edit, &mut Vec::new()).unwrap();

  assert_eq!(record.descriptions["ko"], "Translated.");
  assert_eq!(record.titles["ja"], "Put right");
}

#[test]
fn a_listing_out_of_shape_is_refused_and_changes_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();

  shared(&kept, &service, &share_of("v1", note("week-kit"))).unwrap();

  let file = dir.path().join("listing.json");
  let set = |listing: Value| {
    fs::write(&file, listing.to_string()).unwrap();

    let file = file.to_str().unwrap();
    let words = ["catalogue", "listing", "--company", "3", "17-week-kit", "--listing", file];

    pocket_command(dir.path()).args(words).output().unwrap()
  };
  let large = "x".repeat(64 * 1024 + 1);

  for (listing, why) in [
    (json!({ "links": { "website": "http://example.com" } }), "https"),
    (json!({ "icon": { "svg": large } }), "more than"),
    (json!({ "category": "widgets" }), "no category"),
  ] {
    let done = set(listing);
    let said = String::from_utf8_lossy(&done.stderr).into_owned();

    assert!(done.status.code() == Some(1) && said.contains(why), "{said}");
  }

  assert_eq!(kept.get("17-week-kit").unwrap().listing, Listing::default());
  assert_eq!(set(json!({ "category": "utilities" })).status.code(), Some(0));
  assert!(
    shared(&kept, &service, &share_of("v2", described("category = \"widgets\"")))
      .unwrap_err()
      .contains("no category")
  );
}

const CALM_VOICE: &str = r#"[voice]
name = "calm"
title = "Calm"
description = "A calm voice."
speaks = "en"
source = "Recorded by the maker."
license = "CC BY 4.0"
license_url = "https://example.com/terms"

[reading]
reference_words = "The morning is quiet."
temperature = 0.7
speed = 1.2
pauses = 0.5
names = [{ written = "BMO", latin = "Beemo" }]

[[file]]
name = "reference.wav"
path = "audio/calm.wav"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
bytes = 1024

[origin]
repository = "https://github.com/example/voices"
commit = "1111111111111111111111111111111111111111"
"#;

fn voice(text: &str) -> Bundle {
  Bundle {
    pictures: None,
    files: BTreeMap::from([("voice.toml".to_owned(), text.to_owned())]),
  }
}

#[test]
fn a_voice_a_persona_or_both_read_as_a_plugin_that_says_where_the_voice_comes_from_and_its_terms() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let persona =
    || piece("persona.md", "name: deck-crew\ndescription: A brisk deck hand.\n", "You are brisk.");
  let shown = json!({
    "speaks": "en",
    "source": "Recorded by the maker.",
    "license": "CC BY 4.0",
    "licenseUrl": "https://example.com/terms",
    "files": [{ "name": "reference.wav", "bytes": 1024 }],
    "repository": "https://github.com/example/voices",
  });

  let read = catalogue::preview(dir.path(), &voice(CALM_VOICE), None).unwrap();

  assert_eq!((read["kind"].as_str(), read["name"].as_str()), (Some("voice"), Some("calm")));
  assert_eq!(read["parts"][0]["voice"], shown);

  let record = shared(&kept, &service, &share_of("v1", voice(CALM_VOICE))).unwrap();
  let stored = kept.get(&record.id).unwrap();

  assert_eq!(serde_json::to_value(&stored.versions[0].parts[0].voice).unwrap(), shown);

  let both = plugin("crew", &[("personas/deck-crew", persona()), ("voices/calm", voice(CALM_VOICE))]);
  let read = catalogue::preview(dir.path(), &both, None).unwrap();
  let record = shared(&kept, &service, &share_of("v1", both)).unwrap();

  assert_eq!(held(&record.versions[0]), vec![("persona", "deck-crew"), ("voice", "calm")]);
  assert_eq!(read["parts"][1]["voice"], shown);
  assert_eq!(serde_json::to_value(&record.versions[0].parts).unwrap(), read["parts"]);

  // A part without a voice is written as every part was before voices stood, and reads back.
  let alone = shared(&kept, &service, &share_of("v1", persona())).unwrap();

  assert!(read["parts"][0].get("voice").is_none());
  assert_eq!(kept.get(&alone.id).unwrap().versions[0].parts[0].voice, None);

  let bare = CALM_VOICE.split("[origin]").next().unwrap();
  let read = catalogue::preview(dir.path(), &voice(bare), None).unwrap();

  assert!(read["parts"][0]["voice"].get("repository").is_none(), "an origin is not required");
}

#[test]
fn a_voice_without_its_source_or_terms_or_naming_what_it_may_not_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let refused = |from: &str, to: &str| {
    assert!(CALM_VOICE.contains(from), "{from}");
    catalogue::preview(dir.path(), &voice(&CALM_VOICE.replacen(from, to, 1)), None).unwrap_err()
  };

  for (from, to, why) in [
    ("source = \"Recorded by the maker.\"\n", "", "source"),
    ("license = \"CC BY 4.0\"\n", "", "license"),
    ("license = \"CC BY 4.0\"", "license = \" \"", "says no license"),
    ("https://example.com/terms", "http://example.com/terms", "no https address"),
    ("speaks = \"en\"", "speaks = \"en\"\ncolour = \"red\"", "unknown field"),
    ("[reading]", "[effect]\nfilter = \"anull\"\n\n[reading]", "unknown field"),
    ("temperature = 0.7", "temperature = 2.0", "reading.temperature"),
    ("speed = 1.2", "speed = 1.6", "reading.speed"),
    ("pauses = 0.5", "pauses = 0.05", "reading.pauses"),
    (", latin = \"Beemo\"", "", "reading.names"),
    ("audio/calm.wav", "../calm.wav", "inside the repository"),
    ("audio/calm.wav", "/audio/calm.wav", "inside the repository"),
    ("0000000000", "ABCDEF0000", "sha256"),
    ("bytes = 1024", "bytes = 20971521", "bytes"),
    ("name = \"reference.wav\"", "name = \"model.pth\"", "no voice holds"),
    ("name = \"reference.wav\"", "name = \"adapter.safetensors\"", "names no reference.wav"),
    ("github.com/example/voices", "example.com/voices", "origin"),
    ("1111111111111111111111111111111111111111", "main", "origin.commit"),
  ] {
    let said = refused(from, to);

    assert!(said.contains(why), "{from} -> {to}: {said}");
  }
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"/>";

// A PNG or JPEG of one colour, made here so no binary file is kept.
fn raster(format: ImageFormat, width: u32, shade: u8) -> Vec<u8> {
  let mut bytes = Cursor::new(Vec::new());

  RgbImage::from_pixel(width, 2, Rgb([shade; 3])).write_to(&mut bytes, format).unwrap();
  bytes.into_inner()
}

fn png(shade: u8) -> Vec<u8> {
  raster(ImageFormat::Png, 2, shade)
}

// The bundle with the raster files given beside its texts.
fn with_pictures(mut one: Bundle, pictures: &[(&str, Vec<u8>)]) -> Bundle {
  one.pictures = Some(
    pictures
      .iter()
      .map(|(path, bytes)| ((*path).to_owned(), STANDARD.encode(bytes)))
      .collect(),
  );
  one
}

fn previewed(bundle: &Bundle) -> Result<Value, String> {
  let dir = tempfile::tempdir().unwrap();

  catalogue::preview(dir.path(), bundle, None)
}

#[test]
fn each_picture_format_is_read_and_one_that_does_not_hold_is_refused_with_its_code() {
  let jpeg = raster(ImageFormat::Jpeg, 2, 9);

  for (path, bytes, kind) in [("icon.png", png(1), "image/png"), ("icon.jpg", jpeg, "image/jpeg")] {
    let read =
      previewed(&with_pictures(described(&format!("icon = \"{path}\"")), &[(path, bytes.clone())]))
        .unwrap();
    let icon = &read["listing"]["icon"]["picture"];

    assert_eq!((icon["type"].as_str(), icon["width"].as_u64()), (Some(kind), Some(2)));
    assert_eq!(read["pictureFiles"][icon["sha256"].as_str().unwrap()], path);
  }

  let mut drawn = described("icon = \"icon.svg\"");

  drawn.files.insert("icon.svg".to_owned(), SVG.to_owned());

  let read = previewed(&drawn).unwrap();

  assert_eq!(read["listing"]["icon"]["svg"], SVG);
  assert_eq!(read["pictureFiles"].as_object().unwrap().values().collect::<Vec<_>>(), ["icon.svg"]);

  let whole = png(1);
  let mut padded = whole.clone();

  padded.resize(512 * 1024 + 1, 0);

  let entities = format!("<!DOCTYPE svg [<!ENTITY a \"a\">]><svg>{}</svg>", "&a;".repeat(17));

  for (bytes, code) in [
    (whole[..whole.len() / 2].to_vec(), "picture-unreadable: "),
    (b"a note, not a picture".to_vec(), "picture-unreadable: "),
    (entities.into_bytes(), "picture-unreadable: "),
    (padded, "picture-too-large: "),
    ([0xfe; 70 * 1024].to_vec(), "picture-unreadable: "),
    (raster(ImageFormat::Png, 4097, 1), "picture-too-large: "),
  ] {
    let one = with_pictures(described("icon = \"icon.png\""), &[("icon.png", bytes)]);
    let why = previewed(&one).unwrap_err();

    assert!(why.starts_with(code) && why.contains("icon.png"), "{why}");
  }

  let absent = with_pictures(described("pictures = [\"gone.png\"]"), &[]);

  assert!(previewed(&absent).unwrap_err().starts_with("picture-missing: "));

  let nine = format!("pictures = [{}]", ["\"a.png\""; 9].join(", "));

  assert!(previewed(&described(&nine)).unwrap_err().starts_with("picture-too-many: "));

  // A source kept as text alone holds no raster file to name, and shares all the same.
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let alone = described("icon = \"icon.png\"\nicon_name = \"calendar\"\npictures = [\"a.png\"]");
  let record = shared(&kept, &service, &share_of("v1", alone)).unwrap();

  assert_eq!(serde_json::to_value(&record.listing).unwrap()["icon"], json!({ "name": "calendar" }));
  assert!(record.listing.pictures.is_empty());
}

#[test]
fn every_kind_of_plugin_reads_its_icon_and_pictures_the_same_way() {
  let lines = "icon = \"art/icon.png\"\npictures = [\"art/a.png\"]";
  let art = [("art/icon.png", png(1)), ("art/a.png", png(2))];
  let manifest = |name: &str, point: &str, file: &str| {
    format!("name = \"{name}\"\n{lines}\n[contributes]\n{point} = [\"{file}\"]\n")
  };
  let persona = extended(
    piece("persona.md", "name: guide\ndescription: Guides.\n", "Be kind."),
    &manifest("guide", "personas", "persona.md"),
  );
  let skilled = described(lines);
  let mut several = plugin("kit", &[("skills/one", note("one")), ("skills/two", note("two"))]);
  let extension =
    several.files["bmo-extension.toml"].replace("name = \"kit\"", &format!("name = \"kit\"\n{lines}"));

  several.files.insert("bmo-extension.toml".to_owned(), extension);

  let listings =
    [persona, skilled, several].map(|one| previewed(&with_pictures(one, &art)).unwrap()["listing"].clone());

  assert_eq!(listings[0]["pictures"].as_array().unwrap().len(), 1);
  assert!(
    listings
      .iter()
      .all(|one| one["icon"] == listings[0]["icon"] && one["pictures"] == listings[0]["pictures"])
  );

  // A repository written for another tool leaves out what does not hold.
  let mut theirs = note("week-kit");

  theirs.files = BTreeMap::from([
    ("skills/week-kit/SKILL.md".to_owned(), theirs.files["SKILL.md"].clone()),
    (
      ".codex-plugin/plugin.json".to_owned(),
      json!({ "name": "week-kit", "interface": { "composerIcon": "./art/icon.png", "screenshots": ["./art/a.png", "gone.png", 3] } })
        .to_string(),
    ),
  ]);

  let read = previewed(&with_pictures(theirs, &art)).unwrap();

  assert_eq!(read["listing"]["icon"], listings[0]["icon"]);
  assert_eq!(read["listing"]["pictures"], listings[0]["pictures"]);
}

#[test]
fn a_shared_picture_is_kept_and_handed_out_only_for_the_listing_that_names_it() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let drawn = |shade: u8| with_pictures(described("pictures = [\"a.png\"]"), &[("a.png", png(shade))]);
  let first = shared(&kept, &service, &share_of("v1", drawn(1))).unwrap();
  let old = first.listing.pictures[0].sha256.clone();
  let read = kept.picture("17-week-kit", &old).unwrap();

  assert_eq!(read, json!({ "type": "image/png", "data": STANDARD.encode(png(1)) }));

  let source = kept.source("17-week-kit", None).unwrap();

  assert_eq!(source["sourceHash"], source_hash(&drawn(1).files));
  assert_eq!(source["files"], json!(drawn(1).files));

  let second = shared(&kept, &service, &share_of("v2", drawn(2))).unwrap();
  let new = &second.listing.pictures[0].sha256;
  let held = dir.path().join("tool-host/catalogue/3/pictures/17-week-kit");

  assert!(!held.join(&old).exists() && held.join(new).exists());
  assert!(kept.picture("17-week-kit", &old).unwrap_err().starts_with("picture-missing: "));

  let other = with_pictures(
    extended(
      note("other"),
      "name = \"other\"\npictures = [\"a.png\"]\n[contributes]\nskills = [\"SKILL.md\"]\n",
    ),
    &[("a.png", png(3))],
  );
  let other = shared(&kept, &service, &share_of("v1", other)).unwrap();

  for hash in [other.listing.pictures[0].sha256.as_str(), "../../apps/17-week-kit.json"] {
    let words = ["catalogue", "picture", "--company", "3", "17-week-kit", "--sha256", hash];
    let done = pocket_command(dir.path()).args(words).output().unwrap();

    assert_eq!(done.status.code(), Some(1), "{hash}");
  }
}

#[test]
fn a_listing_edit_sets_reorders_and_removes_pictures_and_a_refused_one_changes_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let service = AccountService::start(false);
  let kept = Catalogue::of(dir.path(), "3").unwrap();
  let held = dir.path().join("tool-host/catalogue/3/pictures/17-week-kit");
  let set = |edit: Value| {
    let edit = ListingEdit::read(&edit.to_string())?;

    catalogue::set_listing(&kept, "17-week-kit", &edit, &mut Vec::new())
  };
  let hashes = |record: &catalogue::Record| -> Vec<String> {
    record.listing.pictures.iter().map(|one| one.sha256.clone()).collect()
  };
  let files = || fs::read_dir(&held).map_or(0, Iterator::count);
  let data = |shade: u8| json!({ "data": STANDARD.encode(png(shade)) });

  shared(&kept, &service, &share_of("v1", note("week-kit"))).unwrap();

  let record = set(json!({ "icon": { "picture": data(1) }, "pictures": [data(2), data(3)] })).unwrap();
  let both = hashes(&record);

  assert_eq!((both.len(), files()), (2, 3));

  let record = set(json!({ "pictures": [{ "sha256": both[1] }, { "sha256": both[0] }] })).unwrap();

  assert_eq!(hashes(&record), [both[1].clone(), both[0].clone()]);

  let record = set(json!({ "pictures": [{ "sha256": both[0] }] })).unwrap();

  assert_eq!((hashes(&record), files()), (vec![both[0].clone()], 2));

  let stood = kept.get("17-week-kit").unwrap();

  for (edit, code) in [
    (
      json!({ "title": "Mine", "pictures": [data(4), { "sha256": both[1] }] }),
      "picture-missing: ",
    ),
    (json!({ "pictures": [data(4), { "data": "bm90IG9uZQ==" }] }), "picture-unreadable: "),
    (json!({ "pictures": (0..9).map(|_| data(4)).collect::<Vec<_>>() }), "picture-too-many: "),
  ] {
    let why = set(edit).unwrap_err();

    assert!(why.starts_with(code), "{why}");
  }

  assert_eq!((kept.get("17-week-kit").unwrap(), files()), (stood, 2));

  let declared = service.kept().len();
  let mut refused = share_of("v2", note("week-kit"));

  refused.listing =
    Some(ListingEdit::read(&json!({ "pictures": [{ "sha256": both[1] }] }).to_string()).unwrap());
  assert!(shared(&kept, &service, &refused).unwrap_err().starts_with("picture-missing: "));
  assert_eq!(service.kept().len(), declared);

  // The publisher keeps a picture as the version's manifest brings others.
  let mut third = share_of("v3", with_pictures(described("pictures = [\"a.png\"]"), &[("a.png", png(5))]));

  third.listing =
    Some(ListingEdit::read(&json!({ "pictures": [{ "sha256": both[0] }] }).to_string()).unwrap());

  let record = shared(&kept, &service, &third).unwrap();

  assert_eq!((hashes(&record), files()), (vec![both[0].clone()], 2));

  let record = set(json!({ "icon": null, "pictures": [] })).unwrap();

  assert!(record.listing.icon.is_none() && record.listing.pictures.is_empty());
  assert_eq!(files(), 0);
}
