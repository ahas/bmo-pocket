//! A public index built from a stand-in for GitHub and local repositories: the blocked left out, an unreadable one
//! refused with why, a repository read again only once pushed to, and what a failed read keeps.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use chrono::{DateTime, TimeDelta, Utc};
use image::{ImageFormat, RgbImage};
use mcp_host::catalogue::index::Github;
use mcp_host::catalogue::public::{Run, build};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Listing = Arc<Mutex<Vec<Value>>>;

fn found(name: &str, pushed: &str, topics: &[&str]) -> Value {
  json!({ "full_name": name, "private": false, "stargazers_count": 7, "pushed_at": pushed, "topics": topics })
}

fn git(folder: &Path, words: &[&str]) {
  let ran = Command::new("git")
    .args(["-c", "user.name=tester", "-c", "user.email=tester", "-c", "commit.gpgsign=false"])
    .args(words)
    .current_dir(folder)
    .status()
    .unwrap();

  assert!(ran.success(), "git {words:?}");
}

fn publish(root: &Path, name: &str, file: &str, content: &str) {
  publish_files(root, name, &[(file, content.as_bytes())]);
}

// Replaces the bare repository `<root>/<name>.git` by one commit of the files given.
fn publish_files(root: &Path, name: &str, files: &[(&str, &[u8])]) {
  let work = root.join("work").join(name);
  let bare = root.join(format!("{name}.git"));
  let _ = fs::remove_dir_all(&work);
  let _ = fs::remove_dir_all(&bare);

  fs::create_dir_all(&work).unwrap();
  git(&work, &["init", "-q", "-b", "main"]);

  for (file, content) in files {
    fs::create_dir_all(work.join(file).parent().unwrap()).unwrap();
    fs::write(work.join(file), content).unwrap();
  }

  git(&work, &["add", "-A"]);
  git(&work, &["commit", "-q", "-m", "one"]);
  git(&work, &["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
}

fn skill(name: &str, description: &str) -> String {
  format!("---\nname: {name}\ndescription: {description}\n---\nWrite it down.\n")
}

struct List {
  dir: tempfile::TempDir,
  listing: Listing,
  github: Github,
}

impl List {
  async fn new(config: &str) -> Self {
    let dir = tempfile::tempdir().unwrap();
    let listing = Listing::default();
    let search = |State(listing): State<Listing>| async move {
      let items = listing.lock().unwrap().clone();

      axum::Json(json!({ "total_count": items.len(), "incomplete_results": false, "items": items }))
    };
    let app = Router::new()
      .route("/search/repositories", get(search))
      .fallback(|| async { axum::http::StatusCode::NOT_FOUND })
      .with_state(listing.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let github = Github::new(&format!("http://{}", listener.local_addr().unwrap()), None).unwrap();

    tokio::spawn(async move { axum::serve(listener, app).await });
    fs::write(dir.path().join("index.toml"), config).unwrap();

    Self {
      dir,
      listing,
      github,
    }
  }

  fn state(&self) -> PathBuf {
    self.dir.path().join("listed.json")
  }

  async fn try_run(&self, now: DateTime<Utc>) -> Result<(), String> {
    let root = self.dir.path();
    let git = format!("file://{}", root.display());
    let run = Run {
      config: &root.join("index.toml"),
      state: &self.state(),
      out: &root.join("out"),
      repository: "keeper/list",
      github: &self.github,
      git: &git,
      now,
    };

    build(&run, &mut Vec::new()).await
  }

  async fn run(&self, now: DateTime<Utc>) -> (Value, Value) {
    let root = self.dir.path();

    self.try_run(now).await.unwrap();

    let read = |path: PathBuf| serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();

    (read(root.join("out/index.json")), read(self.state()))
  }
}

fn listed(index: &Value) -> Vec<&str> {
  index["plugins"]
    .as_array()
    .unwrap()
    .iter()
    .map(|one| one["repository"].as_str().unwrap())
    .collect()
}

#[tokio::test]
async fn the_blocked_are_left_out_and_an_unreadable_repository_is_refused_with_why() {
  let list = List::new(
    "title = \"Plugins\"\ntopic = \"plug\"\n[[blocked]]\nowner = \"Villain\"\nreason = \"malicious\"\n",
  )
  .await;

  publish(list.dir.path(), "maker/notes", "SKILL.md", &skill("notes", "Takes notes."));
  publish(list.dir.path(), "villain/notes", "SKILL.md", &skill("notes", "Takes notes."));
  publish(list.dir.path(), "maker/empty", "README.md", "No plugin.\n");
  publish(list.dir.path(), "maker/long", "SKILL.md", &skill("long", &"a".repeat(1025)));
  publish(list.dir.path(), "maker/pack", "skills/notes/SKILL.md", &skill("notes", "Takes notes."));
  *list.listing.lock().unwrap() =
    ["maker/notes", "villain/notes", "maker/empty", "maker/long", "maker/pack"]
      .map(|name| found(name, "2026-01-01T00:00:00Z", &["plug"]))
      .to_vec();

  let (index, state) = list.run(Utc::now()).await;

  assert_eq!(listed(&index), ["maker/notes", "maker/pack"]);
  assert_eq!(index["plugins"][1]["descriptions"], json!({}));

  let one = &index["plugins"][0];

  assert_eq!(one["kind"], "skill");
  assert_eq!(one["titles"], json!({ "en": "notes" }));
  assert_eq!(one["kinds"], json!({ "skill": 1 }));
  assert_eq!(one["stars"], 7);
  assert_eq!(one["adult"], false);
  assert_eq!(index["report"], "https://github.com/keeper/list/issues/new?template=report.yml");
  assert_eq!(index["blocked"], json!([{ "owner": "Villain", "reason": "malicious" }]));
  assert!(state["repositories"]["maker/empty"]["refused"].is_string());
  assert!(state["repositories"]["maker/long"]["refused"].is_string());
  assert!(state["repositories"].get("villain/notes").is_none());
}

#[tokio::test]
async fn a_repository_is_read_again_once_pushed_to_and_a_failed_read_keeps_what_stood() {
  let list = List::new("title = \"Plugins\"\ntopic = \"plug\"\n").await;
  let start = Utc::now();
  let push = |pushed: &str, topics: &[&str]| {
    *list.listing.lock().unwrap() = vec![found("maker/notes", pushed, topics)];
  };

  publish(list.dir.path(), "maker/notes", "SKILL.md", &skill("notes", "First."));
  push("2026-01-01T00:00:00Z", &["plug", "nsfw"]);

  let (first, _) = list.run(start).await;
  let written = fs::read_to_string(list.state()).unwrap();

  assert_eq!(first["plugins"][0]["adult"], true);

  publish(list.dir.path(), "maker/notes", "SKILL.md", &skill("notes", "Second."));
  push("2026-01-01T00:00:00Z", &["plug"]);

  let (unpushed, _) = list.run(start + TimeDelta::days(1)).await;

  assert_eq!(unpushed["plugins"][0]["commit"], first["plugins"][0]["commit"]);
  assert_eq!(unpushed["plugins"][0]["adult"], false);
  assert_eq!(fs::read_to_string(list.state()).unwrap(), written);

  list.run(start + TimeDelta::days(31)).await;
  assert_ne!(fs::read_to_string(list.state()).unwrap(), written);

  push("2026-02-01T00:00:00Z", &["plug"]);

  let (second, _) = list.run(start + TimeDelta::days(32)).await;

  assert_eq!(second["plugins"][0]["descriptions"], json!({ "en": "Second." }));

  fs::remove_dir_all(list.dir.path().join("maker/notes.git")).unwrap();
  push("2026-03-01T00:00:00Z", &["plug"]);

  let written = fs::read_to_string(list.state()).unwrap();
  let (failed, state) = list.run(start + TimeDelta::days(33)).await;

  assert_eq!(failed["plugins"][0]["commit"], second["plugins"][0]["commit"]);
  assert_eq!(state["repositories"]["maker/notes"]["pushedAt"], "2026-02-01T00:00:00Z");
  assert_eq!(fs::read_to_string(list.state()).unwrap(), written);
}

#[tokio::test]
async fn an_icon_file_is_listed_and_an_older_reading_is_made_once_more() {
  let list = List::new("title = \"Plugins\"\ntopic = \"plug\"\n").await;
  let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
  let mut png = Cursor::new(Vec::new());

  RgbImage::new(2, 2).write_to(&mut png, ImageFormat::Png).unwrap();

  let png = png.into_inner();
  let described = skill("notes", "Takes notes.");

  for (name, file, content) in
    [("maker/drawn", "icon.svg", svg.as_bytes()), ("maker/shot", "art/i.png", &png)]
  {
    let manifest = format!("name = \"notes\"\nicon = \"{file}\"\n[contributes]\nskills = [\"SKILL.md\"]\n");

    publish_files(
      list.dir.path(),
      name,
      &[
        ("SKILL.md", described.as_bytes()),
        ("bmo-extension.toml", manifest.as_bytes()),
        (file, content),
      ],
    );
  }

  *list.listing.lock().unwrap() = ["maker/drawn", "maker/shot"]
    .map(|name| found(name, "2026-01-01T00:00:00Z", &["plug"]))
    .to_vec();

  // Read after the commits, since a listed time is never later than the run's.
  let start = Utc::now();
  let (index, mut state) = list.run(start).await;
  let icon = |path: &str, content: &[u8], kind: &str| json!({ "path": path, "sha256": format!("{:x}", Sha256::digest(content)), "type": kind });

  assert_eq!(index["plugins"][0]["icon"], icon("icon.svg", svg.as_bytes(), "image/svg+xml"));
  assert_eq!(index["plugins"][1]["icon"], icon("art/i.png", &png, "image/png"));

  for kept in state["repositories"].as_object_mut().unwrap().values_mut() {
    kept.as_object_mut().unwrap().remove("readAs");
    kept["plugin"].as_object_mut().unwrap().remove("icon");
  }

  fs::write(list.state(), state.to_string()).unwrap();

  let (again, _) = list.run(start + TimeDelta::days(1)).await;

  assert_eq!(again["plugins"], index["plugins"]);

  let written = fs::read_to_string(list.state()).unwrap();

  publish(list.dir.path(), "maker/drawn", "SKILL.md", &described);

  let (rested, _) = list.run(start + TimeDelta::days(2)).await;

  assert_eq!(rested["plugins"], index["plugins"]);
  assert_eq!(fs::read_to_string(list.state()).unwrap(), written);
}

#[tokio::test]
async fn a_block_that_could_match_nothing_fails_the_run() {
  for named in ["repository = \"https://github.com/maker/notes\"", "owner = \"maker/notes\""] {
    let list =
      List::new(&format!("title = \"P\"\ntopic = \"plug\"\n[[blocked]]\n{named}\nreason = \"rules\"\n"))
        .await;

    assert!(list.try_run(Utc::now()).await.unwrap_err().contains("maker/notes"), "{named}");
  }
}
