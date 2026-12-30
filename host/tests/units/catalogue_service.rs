//! The catalogue as the host serves it (docs/catalogue.md, 「Who sees what」, 「The receiver」 and 「The handover」):
//! the receiver's registration, what a handover takes, and who reads which plugin. The account service is a
//! stand-in on a port of the test's own.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use bmo_pocket_client::catalogue::{
  CatalogueHandover, CatalogueIndexList, CatalogueIndexes, Handed, ItemReceiver, RepositoryRow,
};
use bmo_pocket_client::transport::request_with;
use bmo_pocket_client::{Failure, Pocket, SessionRequest};
use http_body_util::Empty;
use hyper::Request;
use hyper::body::Bytes;
use mcp_host::account::Account;
use mcp_host::catalogue::{self, Catalogue, Share, handover, receiver, store};
use mcp_host::chain::Chain;
use mcp_host::platform_mode::PlatformMode;
use mcp_host::schedule::Schedules;
use serde_json::{Value, json};

use super::console::{face, send};
use super::fixture::{Fixture, ISSUER};
use crate::registry::AccountService;
use crate::support::bundle;

#[derive(Default)]
struct Stood {
  relations: BTreeSet<(String, String, String)>,
  owners: Vec<String>,
  written: Vec<(String, String)>,
}

type Shared = Arc<Mutex<Stood>>;

async fn checked(State(stood): State<Shared>, Json(asked): Json<Value>) -> Json<Value> {
  let text = |name: &str| asked[name].as_str().unwrap_or_default().to_owned();
  let object = text("object");
  let wide = object.rsplit_once(':').map(|(kind, _)| format!("{kind}:*")).unwrap_or_default();
  let stood = stood.lock().unwrap();
  let allowed = [object, wide]
    .into_iter()
    .any(|object| stood.relations.contains(&(text("subject"), text("relation"), object)));

  Json(json!({ "allowed": allowed }))
}

// The unit behind `console-key` views and edits the host and acts for everyone; the one behind `host-key` views and
// edits the host and acts for nobody.
async fn callers(Json(asked): Json<Value>) -> Json<Value> {
  let known = asked["key"] == "console-key" || asked["key"] == "host-key";
  let holds = asked["key"] == "console-key" || (known && asked["for"].is_null());

  Json(json!({ "caller": known.then_some("service:web"), "holds": holds }))
}

async fn owners(State(stood): State<Shared>) -> Json<Value> {
  Json(json!({ "subjects": stood.lock().unwrap().owners }))
}

// A relation written or taken away, as the method and the person it names.
async fn wrote(State(stood): State<Shared>, method: Method, Json(line): Json<Value>) -> StatusCode {
  let subject = line["subject"].as_str().unwrap_or_default().to_owned();

  stood.lock().unwrap().written.push((method.to_string(), subject));
  StatusCode::NO_CONTENT
}

// Person 10 and 20 stand in unit 2 of company 1, person 30 beside them, person 40 in company 9.
async fn resolved(
  Path(key): Path<String>,
  Query(asked): Query<Vec<(String, String)>>,
) -> (StatusCode, Json<Value>) {
  if key != "personal-apps.share-scope" {
    return (StatusCode::NOT_FOUND, Json(json!({ "code": "no-value" })));
  }

  let path = match asked.first().map(|(_, person)| person.as_str()) {
    Some("40") => json!(["platform", "unit:9"]),
    _ => json!(["platform", "unit:1", "unit:2"]),
  };

  (StatusCode::OK, Json(json!({ "path": path, "value": null })))
}

struct StandIn {
  stood: Shared,
  chain: Chain,
}

impl StandIn {
  async fn start() -> Self {
    let stood = Shared::default();
    let router = Router::new()
      .route("/callers/check", post(callers))
      .route("/relations/check", post(checked))
      .route("/relations/objects", post(|| async { Json(json!({ "every": false, "objects": [] })) }))
      .route("/relations/subjects", post(owners))
      .route("/relations", put(wrote).delete(wrote))
      .route("/chain/kinds/{key}/resolve", get(resolved))
      .route("/chain/kinds/{key}/links/{link}", get(|| async { StatusCode::FORBIDDEN }))
      .route("/units/{unit}", get(|| async { Json(json!({ "left": [], "heads": [], "path": [] })) }))
      .with_state(stood.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move { axum::serve(listener, router).await });

    Self {
      stood,
      chain: Chain {
        mode: PlatformMode::Console,
        address: format!("http://127.0.0.1:{port}"),
        token: "chain-token".to_owned(),
        token_unread: None,
        key: "pocket-key".to_owned(),
      },
    }
  }

  fn hold(&self, subject: &str, relation: &str, object: &str) {
    self.stood.lock().unwrap().relations.insert((
      subject.to_owned(),
      relation.to_owned(),
      object.to_owned(),
    ));
  }
}

// A skill shared into company 1 by person 10 of unit 2, with these targets.
fn share(data_root: &std::path::Path, targets: Value) -> String {
  let service = AccountService::start(false);
  let catalogue = Catalogue::of(data_root, "1").unwrap();
  let asked = Share {
    maker: "10",
    unit: "2",
    version: "1.0.0",
    targets,
    bundle: bundle("weekly", "weekly_summary", ""),
    review_required: false,
    language: None,
    repository_name: None,
    listing: None,
  };

  catalogue::share(&catalogue, &service.chain(), &asked, &mut Vec::new()).unwrap().id
}

fn row(commit: &str, checked_at: i64) -> Handed<RepositoryRow> {
  Handed {
    company: 1,
    item: String::new(),
    row: RepositoryRow {
      repository: "https://example.com/tester/weekly".to_owned(),
      git_ref: "main".to_owned(),
      commit: commit.to_owned(),
      account: "10".to_owned(),
      checked_at,
      ..RepositoryRow::default()
    },
  }
}

fn handing(id: &str, commit: &str, checked_at: i64) -> CatalogueHandover {
  CatalogueHandover {
    github: vec![Handed {
      item: id.to_owned(),
      ..row(commit, checked_at)
    }],
    ..CatalogueHandover::default()
  }
}

fn commit_held(data_root: &std::path::Path, id: &str) -> Option<String> {
  let record = Catalogue::of(data_root, "1").unwrap().get(id).unwrap();

  record.origin?.value.map(|origin| origin.commit)
}

#[test]
fn a_handover_leaves_what_the_host_wrote_or_removed_and_takes_a_change_made_where_it_was_kept() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let id = share(root, json!([{ "company": true }]));
  let catalogue = Catalogue::of(root, "1").unwrap();
  let first = handover::take(root, &handing(&id, "aaa", 1)).unwrap();

  assert_eq!((first.github.given, first.github.held), (1, 1));
  assert_eq!(handover::take(root, &handing(&id, "aaa", 1)).unwrap(), first);

  let mut own = row("bbb", 5).row;

  catalogue::set_origin(&catalogue, &id, Some(own.clone())).unwrap();

  // Only the look upstream moved there, so the host's own stands.
  assert_eq!(handover::take(root, &handing(&id, "aaa", 9)).unwrap().github.kept, 1);
  assert_eq!(commit_held(root, &id).as_deref(), Some("bbb"));

  // A new commit there is an update made after the host's write.
  assert_eq!(handover::take(root, &handing(&id, "ccc", 10)).unwrap().github.held, 1);
  assert_eq!(commit_held(root, &id).as_deref(), Some("ccc"));

  own.commit = "ddd".to_owned();
  catalogue::set_origin(&catalogue, &id, Some(own)).unwrap();
  catalogue::set_origin(&catalogue, &id, None).unwrap();
  handover::take(root, &handing(&id, "ccc", 11)).unwrap();
  assert_eq!(commit_held(root, &id), None);

  assert_eq!(handover::take(root, &handing("no-such", "aaa", 1)).unwrap().github.missing, 1);
}

#[test]
fn a_handover_of_fewer_rows_deletes_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let id = share(root, json!([{ "company": true }]));

  handover::take(root, &handing(&id, "aaa", 1)).unwrap();
  handover::take(root, &CatalogueHandover::default()).unwrap();

  assert_eq!(commit_held(root, &id).as_deref(), Some("aaa"));
}

fn lists(addresses: &[&str]) -> CatalogueIndexes {
  CatalogueIndexes {
    lists: addresses
      .iter()
      .map(|address| CatalogueIndexList {
        address: (*address).to_owned(),
        on: true,
      })
      .collect(),
    blocked: Vec::new(),
  }
}

#[test]
fn a_list_the_host_removed_is_not_brought_back_and_one_added_where_it_was_kept_is_taken() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let handed = |addresses: &[&str]| CatalogueHandover {
    indexes: Some(lists(addresses)),
    ..CatalogueHandover::default()
  };
  let one = "https://example.com/one";
  let two = "https://example.com/two";
  let three = "https://example.com/three";

  handover::take(root, &handed(&[one, two])).unwrap();
  store::write_lists(root, Some(&lists(&[one]))).unwrap();
  handover::take(root, &handed(&[one, two])).unwrap();
  assert_eq!(store::lists(root).unwrap(), lists(&[one]));

  handover::take(root, &handed(&[one, two, three])).unwrap();
  assert_eq!(store::lists(root).unwrap(), lists(&[one, three]));
}

#[tokio::test]
async fn a_receiver_is_registered_by_the_issuer_alone_and_stands_over_a_restart() {
  let fixture = Fixture::rooted(Account::default());
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let issuer = Pocket::at(&socket, ISSUER);
  let standing = ItemReceiver {
    address: "http://127.0.0.1:4100".to_owned(),
  };
  let session = issuer
    .issue(&SessionRequest {
      holder_name: "tester".to_owned(),
      ..SessionRequest::default()
    })
    .await
    .unwrap();

  issuer.set_item_receiver(&standing).await.unwrap();

  let elsewhere = ItemReceiver {
    address: "http://example.com".to_owned(),
  };

  assert!(matches!(issuer.set_item_receiver(&elsewhere).await, Err(Failure::Refused { .. })));

  let another = ItemReceiver {
    address: "http://127.0.0.1:4200".to_owned(),
  };
  let refused = Pocket::at(&socket, &session.token).set_item_receiver(&another).await;

  assert!(matches!(refused, Err(Failure::Refused { status, .. }) if status == StatusCode::FORBIDDEN));

  // Read from the disk, as the next start reads it.
  assert_eq!(receiver::kept(&fixture.data_root()), Some(standing));
}

async fn called(
  socket: &std::path::Path,
  method: Method,
  path: &str,
  token: &str,
  person: &str,
) -> (u16, Value) {
  let headers: &[(&str, &str)] = &[("owner-key", person)];
  let reply = request_with(socket, method, path, Some(token), None, headers).await.unwrap();

  (reply.status.as_u16(), serde_json::from_slice(&reply.body).unwrap_or(Value::Null))
}

fn ids(listed: &Value) -> Vec<&str> {
  listed["apps"].as_array().unwrap().iter().filter_map(|app| app["id"].as_str()).collect()
}

#[tokio::test]
async fn a_catalogue_shows_each_person_what_is_theirs_to_see_and_no_other_account_reads_it() {
  let stand = StandIn::start().await;
  let fixture = Fixture::rooted(Account::reaching(stand.chain.clone()));
  let root = fixture.data_root();
  let id = share(&root, json!([{ "person": 20 }]));
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let list = async |person: &str| {
    called(&socket, Method::GET, &format!("/catalogue/{person}"), "console-key", person).await
  };

  assert_eq!(list("20").await.1["code"], "no-receiver");

  let standing = ItemReceiver {
    address: "http://127.0.0.1:4100".to_owned(),
  };

  Pocket::at(&socket, ISSUER).set_item_receiver(&standing).await.unwrap();

  // An account service that does not yet let the host act for people is no missing right of the person's.
  let (status, said) = list("20").await;

  assert_eq!((status, said["code"].as_str()), (503, Some("no-receiver")));

  stand.hold("service:pocket", "act_for", "web/user:*");
  stand.hold("service:pocket", "viewer", "web/account-model:root");

  assert_eq!(ids(&list("20").await.1), [id.as_str()]);
  assert_eq!(ids(&list("30").await.1), Vec::<&str>::new());
  assert_eq!(ids(&list("40").await.1), Vec::<&str>::new());

  let other = called(&socket, Method::GET, "/catalogue/20", "console-key", "30").await;

  assert_eq!(other.0, 403);

  // A write of an ordinary person's passes without any admin relation.
  let seen = called(&socket, Method::POST, "/catalogue/20/seen", "console-key", "20").await;

  assert_eq!(seen.0, 200);

  let source = format!("/catalogue/30/apps/{id}/source");

  assert_eq!(called(&socket, Method::GET, &source, "console-key", "30").await.0, 404);
}

// A host with a receiver registered and an account service that lets it act for people.
async fn ready(stand: &StandIn) -> Fixture {
  let fixture = Fixture::rooted(Account::reaching(stand.chain.clone()));
  let standing = ItemReceiver {
    address: "http://127.0.0.1:4100".to_owned(),
  };

  stand.hold("service:pocket", "act_for", "web/user:*");
  stand.hold("service:pocket", "viewer", "web/account-model:root");
  std::fs::create_dir_all(fixture.data_root().join("tool-host")).unwrap();
  receiver::keep(&fixture.data_root(), &standing).unwrap();
  fixture
}

#[tokio::test]
async fn a_unit_that_does_not_act_for_the_person_and_a_session_of_another_account_are_refused() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let session = Pocket::at(&socket, ISSUER)
    .issue(&SessionRequest {
      holder_name: "tester".to_owned(),
      owner_account: Some("20".to_owned()),
      ..SessionRequest::default()
    })
    .await
    .unwrap();
  let read = async |account: &str, token: &str| {
    called(&socket, Method::GET, &format!("/catalogue/{account}"), token, account).await.0
  };

  assert_eq!(read("20", "host-key").await, 403);
  assert_eq!(read("20", &session.token).await, 200);
  assert_eq!(read("30", &session.token).await, 403);
}

#[tokio::test]
async fn under_the_console_face_a_person_writes_their_own_catalogue_and_no_admin_is_asked() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let (_, port) = fixture.serve_with_console(face());
  let ask = async |method: Method, path: &str| {
    let asked = Request::builder()
      .method(method)
      .uri(path)
      .header("host", "127.0.0.1")
      .header("authorization", "Bearer console-key")
      .header("owner-key", "20")
      .body(Empty::<Bytes>::new())
      .unwrap();

    send(port, asked).await.status
  };

  assert_eq!(ask(Method::GET, "/catalogue/20").await, StatusCode::OK);
  assert_eq!(ask(Method::POST, "/catalogue/20/seen").await, StatusCode::OK);
  // No removal stands on these paths yet; the console's own guard, which asks `admin` of one, is not in front.
  assert_eq!(ask(Method::DELETE, "/catalogue/20").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_plugin_that_changed_hands_takes_its_old_owner_off() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));

  share(&fixture.data_root(), json!([{ "company": true }]));
  stand.stood.lock().unwrap().owners = vec!["user:99".to_owned()];
  called(&socket, Method::GET, "/catalogue/20", "console-key", "20").await;

  assert_eq!(
    stand.stood.lock().unwrap().written,
    [("DELETE".to_owned(), "user:99".to_owned()), ("PUT".to_owned(), "user:10".to_owned())]
  );
}
