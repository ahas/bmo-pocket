//! Changes of a catalogue (docs/catalogue.md, 「Sharing one」, 「Installing one」 and 「Keeping the copies」). The
//! receiver is a stand-in on a port of the test's own that records what it is asked.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use bmo_pocket_client::catalogue::ItemReceiver;
use bmo_pocket_client::transport::request_with;
use http_body_util::Empty;
use hyper::Request;
use hyper::body::Bytes;
use mcp_host::catalogue::{self, Bundle, Catalogue, Share, receiver};
use mcp_host::schedule::Schedules;
use serde_json::{Value, json};

use super::catalogue_service::{StandIn, ready, share};
use super::console::{face, send};
use super::fixture::Fixture;
use crate::registry::AccountService;
use crate::support::bundle;

#[derive(Default)]
pub(super) struct Received {
  pub(super) asked: Vec<String>,
  refusing: Option<&'static str>,
  /// The last line of the reports to come, `Verdict: install` where none is set.
  pub(super) verdict: Option<&'static str>,
}

pub(super) type Shelf = Arc<Mutex<Received>>;

async fn installed(
  State(shelf): State<Shelf>,
  Path((account, app, verb)): Path<(String, String, String)>,
) -> (StatusCode, Json<Value>) {
  let mut shelf = shelf.lock().unwrap();

  shelf.asked.push(format!("{verb} {account} {app}"));

  match shelf.refusing {
    Some(refusing) if refusing == verb => (
      StatusCode::CONFLICT,
      Json(json!({ "code": "name-taken", "error": "the name is taken" })),
    ),
    _ => (StatusCode::NO_CONTENT, Json(Value::Null)),
  }
}

// A host whose registered receiver is the stand-in answered with.
async fn review(State(shelf): State<Shelf>) -> Json<Value> {
  let mut shelf = shelf.lock().unwrap();

  shelf.asked.push("review".to_owned());
  Json(json!({ "report": shelf.verdict.unwrap_or("Verdict: install") }))
}

pub(super) async fn shelved(stand: &StandIn) -> (Fixture, Shelf) {
  let shelf = Shelf::default();
  let router = Router::new()
    .route("/installed-items/{account}/{app}/{verb}", post(installed))
    .route("/review-runs", post(review))
    .route("/own-items/{account}/{kind}/{name}", get(|| async { StatusCode::NOT_FOUND }))
    .with_state(shelf.clone());
  let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
  let port = listener.local_addr().unwrap().port();

  tokio::spawn(async move { axum::serve(listener, router).await });

  let fixture = ready(stand).await;
  let standing = ItemReceiver {
    address: format!("http://127.0.0.1:{port}"),
  };

  receiver::keep(&fixture.data_root(), &standing).unwrap();
  (fixture, shelf)
}

pub(super) async fn posted(
  socket: &std::path::Path,
  path: &str,
  person: &str,
  body: Value,
) -> (u16, Value) {
  let headers: &[(&str, &str)] = &[("owner-key", person)];
  let reply = request_with(socket, Method::POST, path, Some("console-key"), Some(&body), headers)
    .await
    .unwrap();

  (reply.status.as_u16(), serde_json::from_slice(&reply.body).unwrap_or(Value::Null))
}

fn holds_copy(data_root: &std::path::Path, id: &str, account: &str) -> Option<String> {
  let record = Catalogue::of(data_root, "1").unwrap().get(id).unwrap();

  record.installs.get(account).map(|copy| copy.version.clone())
}

// An app `weekly` of person 10's, shared with the company, `more` added to its manifest.
fn share_app(data_root: &std::path::Path, version: &str, more: &str, extension: Option<&str>) -> String {
  let service = AccountService::start(false);
  let catalogue = Catalogue::of(data_root, "1").unwrap();
  let mut files = bundle("weekly", "weekly_summary", more).files;

  if let Some(manifest) = extension {
    files.insert("bmo-extension.toml".to_owned(), manifest.to_owned());
  }

  let asked = Share {
    maker: "10",
    unit: "2",
    version,
    targets: json!([{ "company": true }]),
    bundle: Bundle {
      files,
      pictures: None,
    },
    review_required: false,
    language: None,
    repository_name: None,
    listing: None,
  };

  catalogue::share(&catalogue, &service.chain(), &asked, &mut Vec::new()).unwrap().id
}

#[tokio::test]
async fn a_dependency_that_is_blocked_places_nothing() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let root = fixture.data_root();
  let id = share_app(
    &root,
    "1.0.0",
    "",
    Some("name = \"weekly\"\ndependencies = [\"team.calendar\"]\n[contributes]\napps = [\"tool.toml\"]\n"),
  );
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let (status, said) = posted(&socket, &format!("/catalogue/20/apps/{id}/install"), "20", json!({})).await;

  assert_eq!((status, said["code"].as_str()), (409, Some("dependency-missing")), "{said}");
  assert!(shelf.lock().unwrap().asked.is_empty());
  assert_eq!(holds_copy(&root, &id, "20"), None);
}

#[tokio::test]
async fn a_receivers_refusal_is_answered_as_said_and_leaves_no_install() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let root = fixture.data_root();
  let id = share(&root, json!([{ "company": true }]));
  let socket = fixture.serve(Arc::new(Schedules::default()));

  shelf.lock().unwrap().refusing = Some("place");

  let (status, said) = posted(&socket, &format!("/catalogue/20/apps/{id}/install"), "20", json!({})).await;

  assert_eq!(
    (status, said["code"].as_str(), said["error"].as_str()),
    (409, Some("name-taken"), Some("the name is taken"))
  );
  assert_eq!(holds_copy(&root, &id, "20"), None);
}

#[tokio::test]
async fn a_persons_copy_is_installed_and_removed_under_the_console_face() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let root = fixture.data_root();
  let id = share(&root, json!([{ "company": true }]));
  let (_, port) = fixture.serve_with_console(face());
  let ask = async |method: Method| {
    let asked = Request::builder()
      .method(method)
      .uri(format!("/catalogue/20/apps/{id}/install"))
      .header("host", "127.0.0.1")
      .header("authorization", "Bearer console-key")
      .header("owner-key", "20")
      .body(Empty::<Bytes>::new())
      .unwrap();

    send(port, asked).await.status
  };

  assert_eq!(ask(Method::POST).await, StatusCode::OK);
  assert_eq!(holds_copy(&root, &id, "20").as_deref(), Some("1.0.0"));
  assert_eq!(ask(Method::DELETE).await, StatusCode::OK);
  assert_eq!(holds_copy(&root, &id, "20"), None);

  let asked = shelf.lock().unwrap().asked.clone();

  assert!(asked.contains(&format!("place 20 {id}")), "{asked:?}");
  assert!(asked.contains(&format!("remove 20 {id}")), "{asked:?}");
}

pub(super) async fn removed(socket: &std::path::Path, id: &str) -> (u16, Value) {
  let path = format!("/catalogue/20/apps/{id}/install");
  let headers: &[(&str, &str)] = &[("owner-key", "20")];
  let reply = request_with(socket, Method::DELETE, &path, Some("console-key"), None, headers)
    .await
    .unwrap();

  (reply.status.as_u16(), serde_json::from_slice(&reply.body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_withdrawn_apps_holder_removes_it_after_its_settings_are_gone() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let root = fixture.data_root();
  // Aimed at nobody: the holder sees it by their copy alone.
  let id = share(&root, json!([]));
  let catalogue = Catalogue::of(&root, "1").unwrap();

  catalogue::install(&catalogue, &id, "20", "1.0.0", "self").unwrap();
  catalogue::withdraw(&catalogue, &id).unwrap();
  stand.stood.lock().unwrap().undeclared = true;

  let socket = fixture.serve(Arc::new(Schedules::default()));
  let (status, said) = removed(&socket, &id).await;

  assert_eq!(status, 200, "{said}");
  assert_eq!(holds_copy(&root, &id, "20"), None);
  assert!(shelf.lock().unwrap().asked.contains(&format!("remove 20 {id}")));
}

#[tokio::test]
async fn removing_what_is_not_held_says_so_and_touches_nothing() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let id = share(&fixture.data_root(), json!([{ "company": true }]));
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let (status, said) = removed(&socket, &id).await;

  assert_eq!((status, said["code"].as_str()), (404, Some("not-installed")), "{said}");
  assert!(stand.stood.lock().unwrap().links.is_empty());
  assert!(shelf.lock().unwrap().asked.is_empty());
}

#[tokio::test]
async fn a_target_beyond_the_share_ceiling_is_refused_and_nothing_is_shared() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let asked = json!({
    "name": "tone",
    "parts": [{ "kind": "persona", "name": "tone", "text": "Calm and short." }],
    "targets": [{ "company": true }],
  });
  let (status, said) = posted(&socket, "/catalogue/10/apps", "10", asked).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("scope-withheld")), "{said}");
  assert!(Catalogue::of(&fixture.data_root(), "1").unwrap().get("10-tone").is_none());
  assert!(stand.stood.lock().unwrap().links.is_empty());
  assert!(shelf.lock().unwrap().asked.is_empty());
}

#[tokio::test]
async fn a_head_among_the_targets_lends_no_other_person_their_standing() {
  let stand = StandIn::start().await;
  let (fixture, _) = shelved(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));

  stand.stood.lock().unwrap().heads.insert(("50".to_owned(), "unit:2".to_owned()));

  let asked = json!({
    "name": "tone",
    "parts": [{ "kind": "persona", "name": "tone", "text": "Calm and short." }],
    "targets": [{ "person": 50 }, { "person": 60 }],
  });
  let (status, said) = posted(&socket, "/catalogue/10/apps", "10", asked).await;

  assert_eq!((status, said["code"].as_str()), (403, Some("scope-withheld")), "{said}");
  assert!(Catalogue::of(&fixture.data_root(), "1").unwrap().get("10-tone").is_none());
}

#[tokio::test]
async fn a_share_is_kept_and_offered_to_the_company_in_the_makers_name() {
  let stand = StandIn::start().await;
  let (fixture, _) = shelved(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let asked = json!({
    "name": "tone",
    "parts": [{ "kind": "persona", "name": "tone", "text": "Calm and short." }],
  });
  let (status, said) = posted(&socket, "/catalogue/10/apps", "10", asked).await;

  assert_eq!((status, said["id"].as_str()), (200, Some("10-tone")), "{said}");

  let links = stand.stood.lock().unwrap().links.clone();
  let key = said["key"].as_str().unwrap();
  let offered = (
    format!("app.{key}.offered"),
    "platform".to_owned(),
    "rules".to_owned(),
    json!({ "rules": [{ "who": "unit:1", "value": true }] }),
  );

  assert!(links.contains(&offered), "{links:?}");
}

#[tokio::test]
async fn keeping_takes_a_copy_away_only_on_the_chains_word() {
  let stand = StandIn::start().await;
  let (fixture, shelf) = shelved(&stand).await;
  let root = fixture.data_root();
  let id = share(&root, json!([{ "company": true }]));
  let catalogue = Catalogue::of(&root, "1").unwrap();

  catalogue::install(&catalogue, &id, "20", "1.0.0", "self").unwrap();

  let offered = format!("app.{}.offered", catalogue.get(&id).unwrap().key);
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let keep = async || posted(&socket, "/catalogue/20/keep", "20", json!({})).await.0;

  stand.stood.lock().unwrap().answers = BTreeMap::from([(offered.clone(), None)]);
  assert_eq!(keep().await, 204);
  assert_eq!(holds_copy(&root, &id, "20").as_deref(), Some("1.0.0"));
  assert!(!shelf.lock().unwrap().asked.iter().any(|one| one.starts_with("remove")));

  stand.stood.lock().unwrap().answers = BTreeMap::from([(offered, Some(json!({ "value": false })))]);
  assert_eq!(keep().await, 204);
  assert_eq!(holds_copy(&root, &id, "20"), None);
}

#[tokio::test]
async fn a_version_asking_for_more_is_not_moved_onto_by_itself() {
  let stand = StandIn::start().await;
  let (fixture, _) = shelved(&stand).await;
  let root = fixture.data_root();
  let id = share_app(&root, "1.0.0", "", None);
  let catalogue = Catalogue::of(&root, "1").unwrap();

  catalogue::install(&catalogue, &id, "20", "1.0.0", "self").unwrap();
  share_app(&root, "1.1.0", "", None);

  let socket = fixture.serve(Arc::new(Schedules::default()));
  let keep = async || posted(&socket, "/catalogue/20/keep", "20", json!({})).await.0;

  assert_eq!(keep().await, 204);
  assert_eq!(holds_copy(&root, &id, "20").as_deref(), Some("1.1.0"));

  share_app(&root, "1.2.0", "\n[permissions]\nnetwork = [\"example.com\"]\n", None);
  assert_eq!(keep().await, 204);
  assert_eq!(holds_copy(&root, &id, "20").as_deref(), Some("1.1.0"));
}
