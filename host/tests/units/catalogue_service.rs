//! The catalogue as the host serves it (docs/catalogue.md, 「Who sees what」 and 「The receiver」): the receiver's
//! registration, what a record on disk reads as, and who reads which plugin. The account service is a stand-in on a
//! port of the test's own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use bmo_pocket_client::catalogue::ItemReceiver;
use bmo_pocket_client::transport::request_with;
use bmo_pocket_client::{Failure, Pocket, SessionRequest};
use http_body_util::Empty;
use hyper::Request;
use hyper::body::Bytes;
use mcp_host::account::Account;
use mcp_host::catalogue::{self, Bundle, Catalogue, Share, receiver};
use mcp_host::chain::Chain;
use mcp_host::install;
use mcp_host::platform_mode::PlatformMode;
use mcp_host::registry::{Pointer, Registry};
use mcp_host::schedule::Schedules;
use serde_json::{Value, json};

use super::console::{face, send};
use super::fixture::{Fixture, ISSUER};
use crate::registry::AccountService;
use crate::support::bundle;

#[derive(Default)]
pub(super) struct Stood {
  relations: BTreeSet<(String, String, String)>,
  owners: Vec<String>,
  pub(super) written: Vec<(String, String)>,
  /// Whether a relation written is refused as naming nobody.
  pub(super) refuses_writes: bool,
  /// The objects a subject is answered as holding.
  pub(super) editable: Vec<String>,
  /// What an account's home unit and a unit are answered with, by their ids.
  pub(super) users: BTreeMap<String, (u16, Value)>,
  pub(super) units: BTreeMap<String, (u16, Value)>,
  pub(super) accounts_asked: usize,
  /// What a setting resolves to, none where the chain does not answer.
  pub(super) answers: BTreeMap<String, Option<Value>>,
  /// Each write on a setting's link: the setting, the link, which part of it and the body.
  pub(super) links: Vec<(String, String, String, Value)>,
  /// Whether a link written is of a setting no longer declared.
  pub(super) undeclared: bool,
  /// Each person heading a link, by the person and the link.
  pub(super) heads: BTreeSet<(String, String)>,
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
// edits the host and acts for nobody; the one behind `acting-key` acts for people who themselves hold nothing.
async fn callers(Json(asked): Json<Value>) -> Json<Value> {
  let key = asked["key"].as_str().unwrap_or_default();
  let known = ["console-key", "host-key", "acting-key"].contains(&key);
  let acting = asked["relation"] == "act_for";
  let holds = key == "console-key" || (known && asked["for"].is_null() && (!acting || key == "acting-key"));

  Json(json!({ "caller": known.then_some("service:web"), "holds": holds }))
}

async fn owners(State(stood): State<Shared>) -> Json<Value> {
  Json(json!({ "subjects": stood.lock().unwrap().owners }))
}

// A relation written or taken away, as the method and the person it names.
async fn wrote(State(stood): State<Shared>, method: Method, Json(line): Json<Value>) -> StatusCode {
  let subject = line["subject"].as_str().unwrap_or_default().to_owned();

  let mut stood = stood.lock().unwrap();
  let refused = stood.refuses_writes && method == Method::PUT;

  stood.written.push((method.to_string(), subject));
  if refused { StatusCode::NOT_FOUND } else { StatusCode::NO_CONTENT }
}

async fn objects(State(stood): State<Shared>) -> Json<Value> {
  Json(json!({ "every": false, "objects": stood.lock().unwrap().editable }))
}

fn answered(said: Option<&(u16, Value)>, otherwise: Value) -> (StatusCode, Json<Value>) {
  match said {
    Some((status, said)) => (StatusCode::from_u16(*status).unwrap(), Json(said.clone())),
    None => (StatusCode::OK, Json(otherwise)),
  }
}

async fn user_unit(State(stood): State<Shared>, Path(user): Path<String>) -> (StatusCode, Json<Value>) {
  let mut stood = stood.lock().unwrap();

  stood.accounts_asked += 1;
  answered(stood.users.get(&user), json!({ "unit": { "id": 1 } }))
}

async fn unit(State(stood): State<Shared>, Path(unit): Path<String>) -> (StatusCode, Json<Value>) {
  answered(stood.lock().unwrap().units.get(&unit), json!({ "left": [], "heads": [], "path": [] }))
}

// Whether the caller writes a link, as the chain answers it to its writers alone.
async fn read_link(
  State(stood): State<Shared>,
  Path((_, link)): Path<(String, String)>,
  headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
  let caller = headers.get("owner-key").and_then(|value| value.to_str().ok()).unwrap_or_default();

  match stood.lock().unwrap().heads.contains(&(caller.to_owned(), link)) {
    true => (StatusCode::OK, Json(json!({ "writable": true }))),
    false => (StatusCode::FORBIDDEN, Json(json!({}))),
  }
}

// Person 10 and 20 stand in unit 2 of company 1, person 30 beside them, person 40 in company 9, persons 50 and 60
// in unit 3 of company 1.
async fn resolved(
  State(stood): State<Shared>,
  Path(key): Path<String>,
  Query(asked): Query<Vec<(String, String)>>,
) -> (StatusCode, Json<Value>) {
  match stood.lock().unwrap().answers.get(&key) {
    Some(Some(answer)) => return (StatusCode::OK, Json(answer.clone())),
    Some(None) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({}))),
    None => {}
  }

  if key != "personal-apps.share-scope" {
    return (StatusCode::NOT_FOUND, Json(json!({ "code": "no-value" })));
  }

  let path = match asked.first().map(|(_, person)| person.as_str()) {
    Some("40") => json!(["platform", "unit:9"]),
    Some("50" | "60") => json!(["platform", "unit:1", "unit:3"]),
    _ => json!(["platform", "unit:1", "unit:2"]),
  };

  (StatusCode::OK, Json(json!({ "path": path, "value": null })))
}

async fn linked(
  State(stood): State<Shared>,
  Path((key, link, part)): Path<(String, String, String)>,
  Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let mut stood = stood.lock().unwrap();

  if stood.undeclared {
    return (StatusCode::NOT_FOUND, Json(json!({ "code": "no-such-kind" })));
  }

  stood.links.push((key, link, part, body));
  (StatusCode::NO_CONTENT, Json(Value::Null))
}

pub(super) struct StandIn {
  pub(super) stood: Shared,
  chain: Chain,
}

impl StandIn {
  pub(super) async fn start() -> Self {
    let stood = Shared::default();
    let router = Router::new()
      .route("/callers/check", post(callers))
      .route("/relations/check", post(checked))
      .route("/relations/objects", post(objects))
      .route("/relations/subjects", post(owners))
      .route("/relations", put(wrote).delete(wrote))
      .route("/chain/kinds/{key}", put(|| async { StatusCode::NO_CONTENT }))
      .route("/chain/kinds/{key}/resolve", get(resolved))
      .route("/chain/kinds/{key}/links/{link}/{part}", put(linked))
      .route("/chain/kinds/{key}/links/{link}", get(read_link))
      .route("/units/{unit}", get(unit))
      .route("/users/{user}/unit", get(user_unit))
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

  /// The account service as a host reaches it.
  pub(super) fn chain(&self) -> Chain {
    self.chain.clone()
  }

  pub(super) fn hold(&self, subject: &str, relation: &str, object: &str) {
    self.stood.lock().unwrap().relations.insert((
      subject.to_owned(),
      relation.to_owned(),
      object.to_owned(),
    ));
  }
}

// A skill shared into company 1 by person 10 of unit 2, with these targets.
pub(super) fn share(data_root: &std::path::Path, targets: Value) -> String {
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

// Records on disk carry a `handed` mark beside an origin, which reads as the origin alone.
#[test]
fn an_origin_kept_with_a_mark_beside_it_is_still_read() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let id = share(root, json!([{ "company": true }]));
  let file = Catalogue::of(root, "1").unwrap().root.join(format!("apps/{id}.json"));
  let mut record: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();

  record["origin"] = json!({ "handed": true, "value": {
    "repository": "https://example.com/tester/weekly", "gitRef": "main", "commit": "aaa",
    "account": "10", "checkedAt": 1, "upstream": "", "waiting": false, "listed": false } });
  std::fs::write(&file, record.to_string()).unwrap();

  let origin = Catalogue::of(root, "1").unwrap().get(&id).unwrap().origin.and_then(|kept| kept.value);

  assert_eq!(origin.map(|origin| origin.commit).as_deref(), Some("aaa"));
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

pub(super) async fn called(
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
pub(super) async fn ready(stand: &StandIn) -> Fixture {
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
async fn a_catalogue_answer_says_the_key_was_taken_unless_the_key_holds_too_little() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let asked = async |key: &str, account: &str, person: &str| {
    let headers: &[(&str, &str)] = &[("owner-key", person)];
    let path = format!("/catalogue/{account}");
    let reply = request_with(&socket, Method::GET, &path, Some(key), None, headers).await.unwrap();

    (reply.status.as_u16(), reply.headers.contains_key("key-taken"))
  };

  assert_eq!(asked("console-key", "20", "20").await, (200, true));
  assert_eq!(asked("console-key", "20", "30").await, (403, true), "another person is named");
  assert_eq!(asked("acting-key", "20", "20").await, (403, true), "the person holds nothing");
  assert_eq!(asked("host-key", "20", "20").await, (403, false), "the unit acts for nobody");
  assert_eq!(asked("unknown-key", "20", "20").await, (401, false));
  assert_eq!(asked(ISSUER, "20", "20").await, (200, false), "a token is no key");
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

// A plugin of an app and an MCP server shared by person 10, its kind the app's.
fn share_kit(data_root: &std::path::Path) -> (String, String) {
  let service = AccountService::start(false);
  let catalogue = Catalogue::of(data_root, "1").unwrap();
  let weekly = bundle("weekly", "weekly_summary", "");
  let mut files: BTreeMap<String, String> = weekly
    .files
    .iter()
    .map(|(path, text)| (format!("apps/weekly/{path}"), text.clone()))
    .collect();

  files.insert(
    "mcp/tracker/mcp.toml".to_owned(),
    "[server]\nname = \"tracker\"\ntitle = \"Tracker\"\ndescription = \"Reads the tracker.\"\ntransport = \"remote\"\nurl = \"https://example.com/mcp\"\n".to_owned(),
  );
  files.insert(
    "bmo-extension.toml".to_owned(),
    "name = \"kit\"\ndisplay_name = \"Week kit\"\ndescription = \"A week's kit.\"\n[contributes]\napps = [\"apps/weekly/tool.toml\"]\nmcp_servers = [\"mcp/tracker/mcp.toml\"]\n".to_owned(),
  );

  let asked = Share {
    maker: "10",
    unit: "2",
    version: "1.0.0",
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
  let record = catalogue::share(&catalogue, &service.chain(), &asked, &mut Vec::new()).unwrap();

  (record.id, record.key)
}

#[test]
fn a_tool_listing_says_what_the_shared_item_under_each_key_is() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let (id, key) = share_kit(root);
  let catalogue = Catalogue::of(root, "1").unwrap();

  catalogue::install(&catalogue, &id, "20", "1.0.0", "self").unwrap();

  let registry = Registry::of(root);

  for (name, app) in [("weekly", Some(key)), ("tracker", Some("part-20-tracker".to_owned())), ("own", None)]
  {
    registry
      .owned("20")
      .point(&Pointer {
        name: name.to_owned(),
        version: "1".to_owned(),
        dir: root.join(name),
        origin: format!("name:{name}"),
        service: None,
        owner: Some("20".to_owned()),
        app,
        put_at: 1,
      })
      .unwrap();
  }

  let mut said = Vec::new();

  install::list_owned(&registry, "20", true, &mut said).unwrap();

  let listed: Value = serde_json::from_str(&said.concat()).unwrap();
  let row = |name: &str| listed.as_array().unwrap().iter().find(|row| row["name"] == name).unwrap().clone();

  assert_eq!(row("weekly")["kind"], "app");
  assert_eq!(row("tracker")["kind"], "mcp");
  assert_eq!(row("tracker")["title"], "Tracker");
  assert_eq!(row("tracker")["titles"]["en"], "Tracker");
  assert!(row("own").get("kind").is_none());
}
