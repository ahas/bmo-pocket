//! What a catalogue takes from outside (docs/catalogue.md, 「Installing from outside」 and 「The public lists」). The
//! repositories are bare ones under a folder of the test's own, the list and the registry stand-ins on its ports.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::extract::Query;
use axum::http::Method;
use axum::routing::get;
use axum::{Json, Router};
use bmo_pocket_client::catalogue::{CatalogueIndexList, CatalogueIndexes, RepositoryRow};
use bmo_pocket_client::transport::request_with;
use bmo_pocket_client::{Pocket, SessionRequest};
use mcp_host::catalogue::upstreams::Upstreams;
use mcp_host::catalogue::{Catalogue, store};
use mcp_host::records::sha256_hex;
use mcp_host::schedule::Schedules;
use serde_json::{Value, json};

use super::catalogue_changes::{Shelf, posted, removed, shelved};
use super::catalogue_service::StandIn;
use super::fixture::{Fixture, ISSUER};

const SKILL: &str = "---\nname: notes\ndescription: Takes notes.\n---\nWrite what was said.\n";
const LIST: &str = "https://lists.example/index.json";

fn git(folder: &Path, words: &[&str]) -> String {
  let ran = Command::new("git")
    .current_dir(folder)
    .args(["-c", "user.name=tester", "-c", "user.email=tester@example.com"])
    .args(words)
    .output()
    .unwrap();

  assert!(ran.status.success(), "git {words:?}: {}", String::from_utf8_lossy(&ran.stderr));
  String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

// `maker/notes` published with these words as its skill; answers the commit.
fn published(root: &Path, words: &str) -> String {
  let work = root.join("work");
  let bare = root.join("maker/notes.git");

  std::fs::create_dir_all(&work).unwrap();

  if !bare.exists() {
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    git(&bare, &["config", "uploadpack.allowFilter", "true"]);
  }

  std::fs::write(work.join("SKILL.md"), words).unwrap();
  git(&work, &["add", "-A"]);
  git(&work, &["commit", "-q", "-m", "one"]);
  git(&work, &["push", "-q", bare.to_str().unwrap(), "main"]);
  git(&work, &["rev-parse", "HEAD"])
}

async fn served(router: Router) -> String {
  let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
  let port = listener.local_addr().unwrap().port();

  tokio::spawn(async move { axum::serve(listener, router).await });
  format!("http://127.0.0.1:{port}")
}

// A list naming these repositories.
fn list_of(repositories: &[&str]) -> Value {
  let plugins: Vec<Value> = repositories
    .iter()
    .map(|repository| {
      json!({
        "repository": repository, "commit": "a".repeat(40), "name": "notes", "kind": "skill",
        "titles": { "en": "Notes" }, "descriptions": {}, "language": "en", "kinds": { "skill": 1 },
        "stars": 1, "updatedAt": "2026-01-01T00:00:00Z", "adult": false,
      })
    })
    .collect();

  json!({
    "format": 1, "title": "List", "site": "https://lists.example", "report": "https://lists.example/report",
    "topic": "plugin", "builtAt": "2026-01-01T00:00:00Z", "plugins": plugins, "blocked": [],
  })
}

fn registry_stand() -> Router {
  async fn skill(Query(asked): Query<BTreeMap<String, String>>) -> Json<Value> {
    Json(json!({ "owner": { "handle": asked["ownerHandle"] }, "latestVersion": { "version": "1.0.0" } }))
  }

  // `tampered` lists another hash than its file's, `flagged` is malware.
  async fn version(axum::extract::Path((slug, _)): axum::extract::Path<(String, String)>) -> Json<Value> {
    let listed = if slug == "tampered" { "0".repeat(64) } else { sha256_hex(SKILL.as_bytes()) };
    let status = if slug == "flagged" { "malicious" } else { "clean" };

    Json(json!({ "version": {
      "files": [{ "path": "SKILL.md", "size": SKILL.len(), "sha256": listed }],
      "security": { "status": status, "hasScanResult": true },
    } }))
  }

  async fn found() -> Json<Value> {
    Json(json!({ "results": [{ "ownerHandle": "maker", "slug": "notes" }] }))
  }

  Router::new()
    .route("/api/v1/search", get(found))
    .route("/api/v1/skills/{slug}", get(skill))
    .route("/api/v1/skills/{slug}/versions/{version}", get(version))
    .route("/api/v1/skills/{slug}/file", get(|| async { SKILL }))
}

struct Outside {
  fixture: Fixture,
  shelf: Shelf,
  repositories: PathBuf,
  commit: String,
  _dir: tempfile::TempDir,
}

fn read_only(root: &Path, address: &str) {
  let setting = CatalogueIndexes {
    lists: vec![CatalogueIndexList {
      address: address.to_owned(),
      on: true,
    }],
    blocked: Vec::new(),
  };

  store::write_lists(root, Some(&setting)).unwrap();
}

// A host whose outside is the test's own, reading one list that names these repositories.
async fn outside(stand: &StandIn, listed: &[&str]) -> Outside {
  let dir = tempfile::tempdir().unwrap();
  let repositories = dir.path().to_owned();
  let commit = published(&repositories, SKILL);
  let list = list_of(listed);
  let lists = served(
    Router::new()
      .route("/lists.example/index.json", get(move || async move { Json(list) }))
      .route("/lists.example/empty.json", get(|| async { Json(list_of(&[])) })),
  )
  .await;
  let (fixture, shelf) = shelved(stand).await;
  let upstreams = Upstreams {
    github: format!("file://{}", repositories.display()),
    lists: Some(lists),
    icons: None,
    clawhub: served(registry_stand()).await,
  };
  let fixture = fixture.reading(upstreams);

  read_only(&fixture.data_root(), LIST);
  Outside {
    fixture,
    shelf,
    repositories,
    commit,
    _dir: dir,
  }
}

async fn called(socket: &Path, method: Method, path: &str, person: &str, body: Value) -> (u16, Value) {
  let headers: &[(&str, &str)] = &[("owner-key", person)];
  let body = (method != Method::GET).then_some(&body);
  let reply = request_with(socket, method, path, Some("console-key"), body, headers).await.unwrap();

  (reply.status.as_u16(), serde_json::from_slice(&reply.body).unwrap_or(Value::Null))
}

fn held(root: &Path, id: &str) -> Option<RepositoryRow> {
  Catalogue::of(root, "1").unwrap().get(id)?.origin?.value
}

const INSTALL: &str = "/catalogue/20/github/install";
const NOTES: &str = "20-notes";

#[tokio::test]
async fn the_lists_are_an_administrators_and_a_blocked_repository_is_not_read() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &[]).await;
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let asked = json!({ "lists": [], "blocked": ["maker"] });
  let (status, _) = called(&socket, Method::PUT, "/catalogue-lists", "20", asked.clone()).await;

  assert_eq!(status, 403);
  stand.hold("user:10", "admin", "platform:root");

  let (status, said) = called(&socket, Method::PUT, "/catalogue-lists", "10", asked.clone()).await;

  assert_eq!((status, said), (200, asked));

  let url = json!({ "url": "maker/notes" });
  let (status, said) = posted(&socket, "/catalogue/20/github/preview", "20", url.clone()).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("repository-blocked")), "{said}");

  let (status, said) = posted(&socket, INSTALL, "20", url).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("repository-blocked")), "{said}");
  assert_eq!(held(&host.fixture.data_root(), NOTES), None);
}

#[tokio::test]
async fn an_install_holds_to_the_commit_shown_and_a_member_names_no_review_road() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &[]).await;
  let root = host.fixture.data_root();
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let (status, shown) =
    posted(&socket, "/catalogue/20/github/preview", "20", json!({ "url": "maker/notes" })).await;

  assert_eq!((status, shown["commit"].as_str()), (200, Some(host.commit.as_str())), "{shown}");
  assert_eq!(held(&root, NOTES), None);

  let moved = json!({ "url": "maker/notes", "commit": "0".repeat(40) });
  let (status, said) = posted(&socket, INSTALL, "20", moved).await;

  assert_eq!((status, said["code"].as_str()), (409, Some("repository-moved")), "{said}");

  let road = json!({ "url": "maker/notes", "reviewRoad": { "provider": "local", "model": "small" } });
  let (status, said) = posted(&socket, INSTALL, "20", road).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("forbidden")), "{said}");
  assert_eq!(held(&root, NOTES), None);

  let asked = json!({ "url": "maker/notes", "commit": host.commit });
  let (status, said) = posted(&socket, INSTALL, "20", asked).await;

  assert_eq!(status, 200, "{said}");
  assert_eq!(held(&root, NOTES).unwrap().commit, host.commit);
}

#[tokio::test]
async fn a_listed_repository_leaves_nothing_unless_the_review_says_install_and_stays_reviewed() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &["maker/notes"]).await;
  let root = host.fixture.data_root();
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let url = json!({ "url": "maker/notes" });

  // A report without a verdict rules nothing and is not kept.
  host.shelf.lock().unwrap().verdict = Some("I cannot tell.");

  let (status, said) = posted(&socket, INSTALL, "20", url.clone()).await;

  assert_eq!((status, said["code"].as_str()), (502, Some("review-unavailable")), "{said}");

  host.shelf.lock().unwrap().verdict = Some("Verdict: do not install");

  let (status, said) = posted(&socket, INSTALL, "20", url.clone()).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("review-refused")), "{said}");
  assert!(Catalogue::of(&root, "1").unwrap().get(NOTES).is_none());

  // The verdict stands for these bytes, whatever the reviewer would say now.
  host.shelf.lock().unwrap().verdict = None;

  let (status, said) = posted(&socket, INSTALL, "20", url.clone()).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("review-refused")), "{said}");
  assert_eq!(host.shelf.lock().unwrap().asked, ["review", "review"]);

  let first = published(&host.repositories, &SKILL.replace("said.", "said, once."));
  let (status, said) = posted(&socket, INSTALL, "20", url).await;

  assert_eq!(status, 200, "{said}");
  assert!(held(&root, NOTES).unwrap().listed);

  // Gone from the list, its next version is reviewed all the same.
  read_only(&root, "https://lists.example/empty.json");
  published(&host.repositories, &SKILL.replace("said.", "said, briefly."));
  host.shelf.lock().unwrap().verdict = Some("Verdict: do not install");

  let update = format!("/catalogue/20/apps/{NOTES}/update");
  let (status, said) = posted(&socket, &update, "20", json!({})).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("review-refused")), "{said}");
  assert_eq!(held(&root, NOTES).unwrap().commit, first);

  published(&host.repositories, &SKILL.replace("said.", "said, shortly."));
  host.shelf.lock().unwrap().verdict = None;

  let (status, said) = posted(&socket, &update, "20", json!({})).await;

  assert_eq!(status, 200, "{said}");
  assert_ne!(held(&root, NOTES).unwrap().commit, first);
}

#[tokio::test]
async fn an_item_removed_and_withdrawn_installs_again_from_the_same_source() {
  for (listed, registry) in [(&["maker/notes"][..], false), (&[][..], false), (&[][..], true)] {
    let stand = StandIn::start().await;
    let host = outside(&stand, listed).await;
    let root = host.fixture.data_root();
    let socket = host.fixture.serve(Arc::new(Schedules::default()));
    let (install, asked) = if registry {
      let base = "/catalogue/20/registries/clawhub";
      let mut pick =
        json!({ "publisher": "maker", "slug": "notes", "version": "1.0.0", "sourceHash": "x" });
      let (_, shown) = posted(&socket, &format!("{base}/preview"), "20", pick.clone()).await;

      pick["sourceHash"] = shown["sourceHash"].clone();
      (format!("{base}/install"), pick)
    } else {
      (INSTALL.to_owned(), json!({ "url": "maker/notes" }))
    };
    let (status, said) = posted(&socket, &install, "20", asked.clone()).await;

    assert_eq!(status, 200, "{said}");

    let (status, said) = removed(&socket, NOTES).await;

    assert_eq!(status, 200, "{said}");

    let withdraw = format!("/catalogue/20/apps/{NOTES}/withdraw");
    let (status, said) = posted(&socket, &withdraw, "20", json!({})).await;

    assert_eq!(status, 200, "{said}");

    let (status, said) = posted(&socket, &install, "20", asked).await;
    let record = Catalogue::of(&root, "1").unwrap().get(NOTES).unwrap();

    assert_eq!(status, 200, "{said}");
    assert_eq!((record.withdrawn, record.owner.as_str(), record.versions.len()), (None, "20", 1));
    assert!(record.installs.contains_key("20"));
  }
}

#[tokio::test]
async fn a_session_neither_sets_the_lists_nor_names_a_review_road_as_an_administrator() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &[]).await;
  let root = host.fixture.data_root();
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let session = Pocket::at(&socket, ISSUER)
    .issue(&SessionRequest {
      holder_name: "tester".to_owned(),
      owner_account: Some("20".to_owned()),
      ..SessionRequest::default()
    })
    .await
    .unwrap();
  let sent = async |method: Method, path: &str, headers: &[(&str, &str)], body: Value| {
    let reply = request_with(&socket, method, path, Some(&session.token), Some(&body), headers).await;

    reply.unwrap().status.as_u16()
  };
  let admin: &[(&str, &str)] = &[("owner-key", "10")];
  let lists = json!({ "lists": [], "blocked": [] });
  let road = json!({ "url": "maker/notes", "reviewRoad": { "provider": "local", "model": "small" } });

  stand.hold("user:10", "admin", "platform:root");

  assert_eq!(sent(Method::PUT, "/catalogue-lists", &[], lists.clone()).await, 403);
  assert_eq!(sent(Method::PUT, "/catalogue-lists", admin, lists).await, 403);
  assert_eq!(sent(Method::POST, INSTALL, admin, road.clone()).await, 403);
  assert_eq!(sent(Method::POST, INSTALL, &[], road).await, 403);
  assert_eq!(store::lists(&root).unwrap().lists[0].address, LIST);
  assert_eq!(held(&root, NOTES), None);
}

#[tokio::test]
async fn the_lists_and_a_registry_are_searched_and_a_clean_skill_installs_as_shown() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &["maker/notes"]).await;
  let root = host.fixture.data_root();
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let read = async |path: &str| called(&socket, Method::GET, path, "20", Value::Null).await;
  let (status, said) = read("/catalogue/20/public?q=notes").await;

  assert_eq!((status, said["items"][0]["repository"].as_str()), (200, Some("maker/notes")), "{said}");

  let registry = "/catalogue/20/registries/clawhub";
  let (status, said) = read(&format!("{registry}/search?q=notes")).await;

  assert_eq!((status, said["items"][0]["slug"].as_str()), (200, Some("notes")), "{said}");

  let pick = json!({ "publisher": "maker", "slug": "notes", "version": "1.0.0", "sourceHash": "x" });
  let (status, shown) = posted(&socket, &format!("{registry}/preview"), "20", pick.clone()).await;

  assert_eq!(status, 200, "{shown}");

  let install = format!("{registry}/install");
  let (status, said) = posted(&socket, &install, "20", pick.clone()).await;

  assert_eq!(status, 400, "{said}");
  assert!(said["error"].as_str().unwrap().contains("no longer what was shown"), "{said}");

  let mut tampered = pick.clone();

  tampered["slug"] = json!("tampered");

  let (status, said) = posted(&socket, &install, "20", tampered).await;

  assert_eq!(status, 400, "{said}");
  assert!(Catalogue::of(&root, "1").unwrap().list().is_empty());

  let mut asked = pick;

  asked["sourceHash"] = shown["sourceHash"].clone();

  let (status, said) = posted(&socket, &install, "20", asked).await;

  assert_eq!(status, 200, "{said}");
  assert!(Catalogue::of(&root, "1").unwrap().get(NOTES).is_some());
}

#[tokio::test]
async fn a_registrys_skill_that_fails_a_gate_is_not_installed() {
  let stand = StandIn::start().await;
  let host = outside(&stand, &[]).await;
  let root = host.fixture.data_root();
  let socket = host.fixture.serve(Arc::new(Schedules::default()));
  let pick =
    |slug: &str| json!({ "publisher": "maker", "slug": slug, "version": "1.0.0", "sourceHash": "x" });
  let registry = "/catalogue/20/registries/clawhub";
  let (status, said) = posted(&socket, &format!("{registry}/preview"), "20", pick("tampered")).await;

  assert_eq!(status, 400, "{said}");
  assert!(said["error"].as_str().unwrap().contains("does not match the hash"), "{said}");

  let (status, shown) = posted(&socket, &format!("{registry}/preview"), "20", pick("flagged")).await;

  assert_eq!((status, shown["verdict"]["state"].as_str()), (200, Some("malicious")), "{shown}");

  let asked = json!({
    "publisher": "maker", "slug": "flagged", "version": "1.0.0", "sourceHash": shown["sourceHash"],
  });
  let (status, said) = posted(&socket, &format!("{registry}/install"), "20", asked).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("review-refused")), "{said}");
  assert!(Catalogue::of(&root, "1").unwrap().get(NOTES).is_none());

  host.shelf.lock().unwrap().verdict = Some("Verdict: refuse");

  let mut asked = pick("notes");
  let (_, shown) = posted(&socket, &format!("{registry}/preview"), "20", asked.clone()).await;

  asked["sourceHash"] = shown["sourceHash"].clone();

  let (status, said) = posted(&socket, &format!("{registry}/install"), "20", asked).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("review-refused")), "{said}");
  assert!(said["error"].as_str().unwrap().contains("Verdict: refuse"), "{said}");
  assert_eq!(host.shelf.lock().unwrap().asked, ["review"]);
  assert!(Catalogue::of(&root, "1").unwrap().get(NOTES).is_none());
  host.shelf.lock().unwrap().verdict = None;

  // A repository's item of the skill's name stands, which the skill would overwrite.
  let (status, said) = posted(&socket, INSTALL, "20", json!({ "url": "maker/notes" })).await;

  assert_eq!(status, 200, "{said}");

  let mut asked = pick("notes");
  let (_, shown) = posted(&socket, &format!("{registry}/preview"), "20", asked.clone()).await;

  asked["sourceHash"] = shown["sourceHash"].clone();

  let (status, said) = posted(&socket, &format!("{registry}/install"), "20", asked).await;

  assert_eq!((status, said["code"].as_str()), (409, Some("name-taken")), "{said}");

  stand
    .stood
    .lock()
    .unwrap()
    .answers
    .insert("catalogue.registry.clawhub.attached".to_owned(), Some(json!({ "value": false })));

  let search = format!("{registry}/search");
  let (status, said) = called(&socket, Method::GET, &search, "20", Value::Null).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("registry-detached")), "{said}");

  stand
    .stood
    .lock()
    .unwrap()
    .answers
    .insert("catalogue.registry.clawhub.attached".to_owned(), None);

  let (status, said) = called(&socket, Method::GET, &search, "20", Value::Null).await;

  assert_eq!((status, said["code"].as_str()), (503, Some("access-unchecked")), "{said}");
}
