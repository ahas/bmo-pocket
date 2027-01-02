//! What the host asks the account service in console mode (docs/mcp-host.md, 「Tokens」): the control socket
//! and the console face admit the key of a unit that holds the relation the call asks and refuse any other,
//! the toolbook is opened to everyone by the host's own line, a session's person is judged where the
//! issuer's file says nothing, a put writes its relations, and the host's declaration reads and stays
//! inside the unit's own namespace. The account service is a stand-in on a port of the test's own.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{post, put};
use axum::{Json, Router};
use bmo_pocket_client::transport::request;
use bmo_pocket_client::{ErrorCode, Failure, Pocket, SessionRequest, ToolCallRequest};
use bmo_tool::Session;
use http::Method;
use mcp_host::account::{Account, RELATIONS};
use mcp_host::async_calls::{AsyncCalls, WakeTries};
use mcp_host::chain::{Chain, capability_subject};
use mcp_host::handler::{Host, Refusal};
use mcp_host::owed::Pace;
use mcp_host::platform_mode::PlatformMode;
use mcp_host::records::Records;
use serde_json::{Value, json};

use super::console::send;
use super::fixture::{CONSOLE, Fixture, ISSUER, MANIFEST_TEXT, SCHEMA, SCRIPT};

use crate::support::console_bundle;

/// What the key of one unit holds, as the stand-in answers it.
#[derive(Default, Clone)]
struct Key {
  caller: String,
  held: Vec<(String, String)>,
  acts_for: Vec<String>,
}

#[derive(Default)]
struct Stood {
  keys: HashMap<String, Key>,
  persons: HashMap<String, Vec<(String, String)>>,
  apps: HashMap<String, Value>,
  declared: Vec<Value>,
  declare_status: u16,
  writes: Vec<(String, Value, Option<String>)>,
  asked: Vec<String>,
  /// The `Caller-Key` each caller check carried.
  checked_under: Vec<Option<String>>,
  down: bool,
  /// The status a relation written is refused with; zero takes it.
  write_status: u16,
  /// How many relations were asked to be written, taken or not.
  tried: usize,
  /// The status a relation check carrying a `Caller-Key` is refused with; zero takes the key.
  key_status: u16,
  /// The `Caller-Key` each relation check carried.
  relations_under: Vec<Option<String>>,
}

type Shared = Arc<Mutex<Stood>>;

// Whether a relation given covers the relation asked: owning and administering edit, editing views.
fn covers(given: &str, asked: &str) -> bool {
  let rank = |relation: &str| match relation {
    "owner" | "admin" => 3,
    "editor" => 2,
    "viewer" => 1,
    _ => 0,
  };

  given == asked || (rank(asked) > 0 && rank(given) >= rank(asked))
}

fn kind_wide(object: &str) -> String {
  object.rsplit_once(':').map(|(kind, _)| format!("{kind}:*")).unwrap_or_default()
}

fn holds(held: &[(String, String)], relation: &str, object: &str) -> bool {
  held
    .iter()
    .any(|(given, on)| covers(given, relation) && (on == object || *on == kind_wide(object)))
}

async fn callers(
  State(stood): State<Shared>,
  headers: HeaderMap,
  Json(asked): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let mut stood = stood.lock().unwrap();

  stood.asked.push(format!("callers {asked}"));
  stood
    .checked_under
    .push(headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned));

  if stood.down {
    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})));
  }

  let (relation, object) = (asked["relation"].as_str().unwrap(), asked["object"].as_str().unwrap());
  let Some(key) = stood.keys.get(asked["key"].as_str().unwrap()).cloned() else {
    return (StatusCode::OK, Json(json!({ "caller": null, "holds": false })));
  };
  let mut allowed = holds(&key.held, relation, object);

  if relation == "act_for" {
    allowed |= key.acts_for.iter().any(|one| one == object || *one == kind_wide(object));
  }

  if let Some(person) = asked["for"].as_str() {
    let namespace = object.split('/').next().unwrap();
    let on = format!("{namespace}/user:{}", person.trim_start_matches("user:"));
    let acts = key.acts_for.iter().any(|one| *one == on || *one == format!("{namespace}/user:*"));
    let person_holds = stood.persons.get(person).is_some_and(|held| holds(held, relation, object));

    allowed = acts && person_holds;
  }

  (StatusCode::OK, Json(json!({ "caller": key.caller, "holds": allowed })))
}

async fn checked(
  State(stood): State<Shared>,
  headers: HeaderMap,
  Json(asked): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let mut stood = stood.lock().unwrap();
  let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);

  stood.relations_under.push(key.clone());

  if stood.key_status != 0 && key.is_some() {
    return (StatusCode::from_u16(stood.key_status).unwrap(), Json(json!({})));
  }

  stood
    .asked
    .push(format!("relation {} {} {}", asked["subject"], asked["relation"], asked["object"]));

  if stood.down {
    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})));
  }

  let held = stood.persons.get(asked["subject"].as_str().unwrap()).cloned().unwrap_or_default();
  let allowed = holds(&held, asked["relation"].as_str().unwrap(), asked["object"].as_str().unwrap());

  (StatusCode::OK, Json(json!({ "allowed": allowed })))
}

async fn objects(State(stood): State<Shared>, Json(asked): Json<Value>) -> (StatusCode, Json<Value>) {
  let stood = stood.lock().unwrap();
  let answer = stood.apps.get(asked["subject"].as_str().unwrap()).cloned().unwrap_or(json!({
    "every": false,
    "objects": [],
  }));

  (StatusCode::OK, Json(answer))
}

async fn written(State(stood): State<Shared>, headers: HeaderMap, Json(asked): Json<Value>) -> StatusCode {
  let key = headers.get("caller-key").and_then(|value| value.to_str().ok()).map(str::to_owned);
  let mut stood = stood.lock().unwrap();

  stood.tried += 1;

  if stood.down {
    return StatusCode::INTERNAL_SERVER_ERROR;
  }

  if stood.write_status != 0 {
    return StatusCode::from_u16(stood.write_status).unwrap();
  }

  // A relation taken stands, so what it says is what a check of it answers.
  stood.persons.entry(asked["subject"].as_str().unwrap().to_owned()).or_default().push((
    asked["relation"].as_str().unwrap().to_owned(),
    asked["object"].as_str().unwrap().to_owned(),
  ));
  stood.writes.push(("PUT".to_owned(), asked, key));
  StatusCode::NO_CONTENT
}

async fn declared(
  State(stood): State<Shared>,
  headers: HeaderMap,
  Json(asked): Json<Value>,
) -> (StatusCode, Json<Value>) {
  let mut stood = stood.lock().unwrap();

  stood.asked.push(format!(
    "declared by {}",
    headers.get("caller-key").and_then(|value| value.to_str().ok()).unwrap_or("nobody")
  ));
  stood.declared.push(asked);

  match stood.declare_status {
    0 => (StatusCode::NO_CONTENT, Json(json!({}))),
    status => (
      StatusCode::from_u16(status).unwrap(),
      Json(json!({ "code": "bad-request", "error": "a line does not stand" })),
    ),
  }
}

pub(crate) struct Stand {
  port: u16,
  stood: Shared,
}

impl Stand {
  pub(crate) async fn start() -> Self {
    let stood: Shared = Arc::default();
    let router = Router::new()
      .route("/callers/check", post(callers))
      .route("/relations/check", post(checked))
      .route("/relations/objects", post(objects))
      .route("/relations", put(written))
      .route("/relations/designed", put(declared))
      .with_state(stood.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move { axum::serve(listener, router).await });
    Self { port, stood }
  }

  fn chain(&self) -> Chain {
    Chain {
      mode: PlatformMode::Console,
      address: format!("http://127.0.0.1:{}", self.port),
      token: "account-token".to_owned(),
      token_unread: None,
      key: "own-key".to_owned(),
    }
  }

  pub(crate) fn account(&self) -> Account {
    Account::reaching(self.chain())
  }

  pub(crate) fn key(&self, key: &str, caller: &str, held: &[(&str, &str)], acts_for: &[&str]) {
    self.stood.lock().unwrap().keys.insert(
      key.to_owned(),
      Key {
        caller: caller.to_owned(),
        held: held
          .iter()
          .map(|(relation, object)| ((*relation).to_owned(), (*object).to_owned()))
          .collect(),
        acts_for: acts_for.iter().map(|one| (*one).to_owned()).collect(),
      },
    );
  }

  pub(crate) fn person(&self, person: &str, held: &[(&str, &str)]) {
    self.stood.lock().unwrap().persons.insert(
      person.to_owned(),
      held
        .iter()
        .map(|(relation, object)| ((*relation).to_owned(), (*object).to_owned()))
        .collect(),
    );
  }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Failure>) -> (StatusCode, ErrorCode) {
  match answer {
    Err(Failure::Refused { status, error }) => (status, error.code),
    other => panic!("not refused: {other:?}"),
  }
}

fn issuing(owner: Option<&str>) -> SessionRequest {
  SessionRequest {
    holder_name: "tester".to_owned(),
    namespaces: ["notes".to_owned()].into(),
    capabilities: ["notes.read".to_owned()].into(),
    owner_account: owner.map(str::to_owned),
    ttl_ms: Some(60_000),
    ..SessionRequest::default()
  }
}

// "the key of a unit the account service answers holds nothing is refused 403": a key whose unit holds no relation on
// the host and one whose unit only views where the call writes. A key no unit has is refused 401.
#[tokio::test]
async fn a_key_the_account_service_does_not_answer_held_is_refused_and_a_held_key_passes() {
  let stand = Stand::start().await;

  stand.key("reader", "unit-a", &[("viewer", "pocket/host:root")], &[]);
  stand.key("writer", "unit-b", &[("editor", "pocket/host:root")], &[]);
  stand.key("nothing", "unit-c", &[], &[]);

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));

  // A key whose unit holds nothing is refused 403, and one no unit has 401, as a revoked session's token
  // is.
  assert_eq!(
    code(Pocket::at(&socket, "nothing").health().await),
    (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
  );
  assert_eq!(
    code(Pocket::at(&socket, "unknown").health().await),
    (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized)
  );

  // A key viewing the host reads, and its unit is not let write.
  assert!(Pocket::at(&socket, "reader").health().await.unwrap().ready);
  assert_eq!(
    code(Pocket::at(&socket, "reader").issue(&issuing(None)).await),
    (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
  );

  // A key editing the host issues and revokes.
  let issued = Pocket::at(&socket, "writer").issue(&issuing(None)).await.unwrap();

  Pocket::at(&socket, "writer").revoke(&issued.token).await.unwrap();

  // The issuer token, the old road, still passes.
  assert!(Pocket::at(&socket, ISSUER).health().await.unwrap().ready);
}

// A key holding `editor pocket/slot:*` and nothing on the host issues a record of slots alone, and no more.
#[tokio::test]
async fn a_key_of_slots_alone_issues_a_record_of_slots_and_does_nothing_else() {
  let stand = Stand::start().await;

  stand.key("narrow", "unit-d", &[("editor", "pocket/slot:*")], &[]);

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));
  let narrow = Pocket::at(&socket, "narrow");
  let slots = SessionRequest {
    holder_name: "tester".to_owned(),
    slots: ["common/page".to_owned()].into(),
    ttl_ms: Some(60_000),
    ..SessionRequest::default()
  };
  let forbidden = (StatusCode::FORBIDDEN, ErrorCode::Forbidden);

  for wider in [
    issuing(None),
    SessionRequest {
      owner_account: Some("7".to_owned()),
      ..slots.clone()
    },
    SessionRequest {
      variables: [("PLOT".to_owned(), "own".to_owned())].into(),
      ..slots.clone()
    },
  ] {
    assert_eq!(code(narrow.issue(&wider).await), forbidden);
  }

  assert_eq!(code(narrow.health().await), forbidden);

  let issued = narrow.issue(&slots).await.unwrap();

  assert!(issued.namespaces.is_empty() && issued.capabilities.is_empty());

  let session = Pocket::at(&socket, &issued.token);
  let other = session
    .call(&ToolCallRequest {
      namespace: "notes".to_owned(),
      name: "note_add".to_owned(),
      input: Default::default(),
    })
    .await;

  assert_eq!(code(other), (StatusCode::NOT_FOUND, ErrorCode::NotFound));
}

#[tokio::test]
async fn a_caller_is_asked_about_under_the_hosts_own_key_where_it_holds_one() {
  let stand = Stand::start().await;

  for key in ["own-key", ""] {
    let account = Account::reaching(Chain {
      key: key.to_owned(),
      ..stand.chain()
    });

    account.admit("reader", "viewer", "pocket/host:root", None).await.unwrap();
  }

  assert_eq!(stand.stood.lock().unwrap().checked_under, [Some("own-key".to_owned()), None]);
}

// The account service that refuses the host's key, as one holding no such key file does, is asked once more
// under the token alone, so the old road goes on answering.
#[tokio::test]
async fn a_call_the_account_service_refuses_with_the_hosts_key_is_made_once_more_under_the_token() {
  for status in [0, 401, 403] {
    let stand = Stand::start().await;

    stand.person("user:7", &[("owner", "pocket/personal:7")]);
    stand.stood.lock().unwrap().key_status = status;

    let held = stand.chain().holds("user:7", "owner", "pocket/personal:7").await;
    let expected = match status {
      0 => vec![Some("own-key".to_owned())],
      _ => vec![Some("own-key".to_owned()), None],
    };

    assert_eq!(held, Ok(true), "{status}");
    assert_eq!(stand.stood.lock().unwrap().relations_under, expected, "{status}");
  }
}

#[tokio::test]
async fn a_key_is_refused_where_the_account_service_does_not_answer() {
  let stand = Stand::start().await;

  stand.key("writer", "unit-b", &[("editor", "pocket/host:root")], &[]);
  stand.stood.lock().unwrap().down = true;

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));

  assert_eq!(
    code(Pocket::at(&socket, "writer").health().await),
    (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized)
  );
  assert!(
    Pocket::at(&socket, ISSUER).health().await.unwrap().ready,
    "the issuer token needs no account service"
  );
}

// A session issued under a key for a person: the unit must act for the person and the person may hold a session.
#[tokio::test]
async fn a_session_issued_under_a_key_for_a_person_needs_the_unit_to_act_for_them() {
  let stand = Stand::start().await;

  stand.key("acting", "unit-a", &[("editor", "pocket/host:root")], &["pocket/user:*"]);
  stand.key("plain", "unit-b", &[("editor", "pocket/host:root")], &[]);
  stand.person("user:7", &[("member", "pocket/session:*")]);

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));

  Pocket::at(&socket, "acting").issue(&issuing(Some("7"))).await.unwrap();
  assert_eq!(
    code(Pocket::at(&socket, "plain").issue(&issuing(Some("7"))).await),
    (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
  );
  assert_eq!(
    code(Pocket::at(&socket, "acting").issue(&issuing(Some("8"))).await),
    (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
  );
  assert_eq!(
    code(Pocket::at(&socket, "acting").issue(&issuing(Some("a1"))).await),
    (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
    "a person is a user by number"
  );
}

// A unit tries again under an older token only where the answer does not say its key was taken.
#[tokio::test]
async fn an_answer_says_the_key_was_taken_unless_the_key_holds_too_little() {
  let stand = Stand::start().await;

  stand.key("acting", "unit-a", &[("editor", "pocket/host:root")], &["pocket/user:*"]);
  stand.key("plain", "unit-b", &[("editor", "pocket/host:root")], &[]);

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));
  let taken = async |key: &str, owner: Option<&str>| {
    let body = serde_json::to_value(issuing(owner)).unwrap();
    let answer = request(&socket, Method::POST, "/tool-sessions", Some(key), Some(&body)).await.unwrap();

    (answer.status, answer.headers.contains_key("key-taken"))
  };

  assert_eq!(taken("acting", None).await, (StatusCode::CREATED, true));
  assert_eq!(
    taken("acting", Some("7")).await,
    (StatusCode::FORBIDDEN, true),
    "the person holds nothing"
  );
  assert_eq!(
    taken("plain", Some("7")).await,
    (StatusCode::FORBIDDEN, false),
    "the unit acts for nobody"
  );
  assert_eq!(taken(ISSUER, None).await, (StatusCode::CREATED, false), "a token is no key");
}

#[test]
fn a_key_holds_no_standing_where_the_host_judges_nothing() {
  let account = Account::default();

  assert!(!account.judges());
  assert!(account.opens_to_anyone("viewer", "pocket/toolbook:shared"));
}

// The deployment's console probe asks the face's four paths under the host's own issuer token and takes 401
// alone (the testbed's docs/deploy.md, 「The console probe」), in console mode as in any, and whether or not
// the account service answers; the reads and the tools face refuse it 401 as well.
#[tokio::test]
async fn the_issuer_token_is_refused_401_on_the_console_face_and_the_tools_face() {
  let stand = Stand::start().await;

  stand.key("console", "unit-w", &[("viewer", "pocket/host:root")], &[]);

  let account = stand.account();
  let fixture = Fixture::judged_by(MANIFEST_TEXT, account.clone());
  let folder = console_bundle();
  let face = mcp_host::console::face(folder.path(), CONSOLE, &account).unwrap();
  let named = |field: &str| face.manifest()[field].as_str().unwrap().to_owned();
  let paths = [
    "/console-manifest".to_owned(),
    named("words"),
    named("bundle"),
    named("stylesheet"),
    "/namespaces".to_owned(),
  ];
  let (_, port) = fixture.serve_with_console(face);
  let other = Fixture::judged_by(MANIFEST_TEXT, account.clone());
  let (_, tools) = other.serve_with_tools();
  let ask = async |port: u16, path: &str, token: &str| {
    let asked = http::Request::builder()
      .uri(format!("http://127.0.0.1:{port}{path}"))
      .header("authorization", format!("Bearer {token}"))
      .header("owner-role", "administrator")
      .header("owner-key", "3")
      .body(http_body_util::Empty::<hyper::body::Bytes>::new())
      .unwrap();

    send(port, asked).await.status
  };

  for down in [false, true] {
    stand.stood.lock().unwrap().down = down;

    for path in &paths {
      assert_eq!(ask(port, path, ISSUER).await, StatusCode::UNAUTHORIZED, "{path} down: {down}");
      assert_eq!(ask(port, path, CONSOLE).await, StatusCode::OK, "{path} down: {down}");
    }

    assert_eq!(ask(tools, "/mcp/notes", ISSUER).await, StatusCode::UNAUTHORIZED, "down: {down}");
  }
}

// The console face: the key of the console's unit reads, and a removal asks the person the console relays.
#[tokio::test]
async fn the_console_face_admits_the_key_of_a_unit_viewing_the_host_and_asks_the_person_of_a_removal() {
  let stand = Stand::start().await;

  stand.key("console", "unit-w", &[("viewer", "pocket/host:root")], &["pocket/user:*"]);
  stand.key("other", "unit-x", &[], &[]);
  stand.key("alone", "unit-y", &[("viewer", "pocket/host:root")], &[]);
  stand.person("user:3", &[("admin", "pocket/host:root")]);
  stand.person("user:4", &[]);

  let account = stand.account();
  let fixture = Fixture::judged_by(MANIFEST_TEXT, account.clone());
  let folder = console_bundle();
  let face = mcp_host::console::face(folder.path(), CONSOLE, &account).unwrap();
  let (_, port) = fixture.serve_with_console(face);
  let ask = |method: Method,
             path: &'static str,
             key: &'static str,
             role: &'static str,
             owner: Option<&'static str>| async move {
    let mut asked = http::Request::builder()
      .method(method)
      .uri(format!("http://127.0.0.1:{port}{path}"))
      .header("authorization", format!("Bearer {key}"))
      .header("owner-role", role);

    if let Some(owner) = owner {
      asked = asked.header("owner-key", owner);
    }

    let answer = send(port, asked.body(http_body_util::Empty::<hyper::body::Bytes>::new()).unwrap()).await;

    (answer.status, answer.taken)
  };
  let read = |path: &'static str, key: &'static str| ask(Method::GET, path, key, "administrator", None);
  let remove = |key: &'static str, owner: Option<&'static str>| {
    ask(Method::DELETE, "/accounts/9", key, "administrator", owner)
  };

  assert_eq!(read("/namespaces", "console").await, (StatusCode::OK, true));
  assert_eq!(read("/namespaces", CONSOLE).await, (StatusCode::OK, false), "a token is no key");
  assert_eq!(read("/namespaces", "other").await, (StatusCode::FORBIDDEN, false));
  assert_eq!(read("/namespaces", "unknown").await, (StatusCode::UNAUTHORIZED, false));
  assert_eq!(read("/console-manifest", "console").await, (StatusCode::OK, true));
  assert_eq!(read("/console-manifest", "unknown").await, (StatusCode::UNAUTHORIZED, false));
  assert_eq!(
    ask(Method::GET, "/namespaces", "console", "member", None).await,
    (StatusCode::FORBIDDEN, true),
    "the reader's role falls short"
  );

  // A removal under the key: the person the console names must hold `admin`, and the unit act for them.
  let (status, taken) = remove("console", Some("3")).await;

  assert_ne!(status, StatusCode::FORBIDDEN);
  assert!(taken);
  assert_eq!(
    remove("console", Some("4")).await,
    (StatusCode::FORBIDDEN, true),
    "the person holds no admin"
  );
  assert_eq!(
    remove("alone", Some("3")).await,
    (StatusCode::FORBIDDEN, false),
    "the unit acts for nobody"
  );
  assert_eq!(remove("console", None).await, (StatusCode::FORBIDDEN, false));
}

// "public toolbook routes are a `public:anyone` line": a read with no Authorization header passes where the host's own
// lines give it to everyone, and not where they do not; one carrying a token the host does not know is refused.
#[tokio::test]
async fn the_toolbook_read_with_no_session_is_opened_by_the_hosts_own_public_line() {
  let stand = Stand::start().await;
  let account = stand.account();

  assert!(account.opens_to_anyone("viewer", "pocket/toolbook:shared"));
  assert!(!account.opens_to_anyone("editor", "pocket/toolbook:shared"));
  assert!(!account.opens_to_anyone("viewer", "pocket/host:root"));
  assert_eq!(
    stand.stood.lock().unwrap().asked.len(),
    0,
    "a route the host's own file opens asks the account service nothing"
  );
}

// "the default that allowed everything when no file stands becomes a relation check".
#[tokio::test]
async fn a_record_naming_no_withheld_file_reaches_the_apps_and_the_personal_tools_its_person_holds() {
  let stand = Stand::start().await;

  stand
    .stood
    .lock()
    .unwrap()
    .apps
    .insert("user:7".to_owned(), json!({ "every": false, "objects": ["pocket/app:almanac"] }));
  stand
    .stood
    .lock()
    .unwrap()
    .apps
    .insert("user:9".to_owned(), json!({ "every": true, "objects": [] }));
  stand.person("user:7", &[("owner", "pocket/personal:7")]);
  stand.person("user:9", &[]);

  let account = stand.account();
  let record = |owner: Option<&str>| Session {
    owner_account: owner.map(str::to_owned),
    ..Session::default()
  };

  // Never judged, a record holds nothing the account service did not say.
  let unjudged = record(Some("7"));

  assert!(account.withheld(&unjudged).holds("almanac"));
  assert!(!account.holds_personal(&unjudged));
  assert_eq!(account.personal_reach(&unjudged), bmo_tool::Reach::default());

  let seven = record(Some("7"));

  account.renew(&seven).await;
  assert!(!account.withheld(&seven).holds("almanac"));
  assert!(account.withheld(&seven).holds("garden-plan"));
  assert!(account.holds_personal(&seven));
  assert!(account.personal_reach(&seven).network && account.personal_reach(&seven).secrets);

  let nine = record(Some("9"));

  account.renew(&nine).await;
  assert!(!account.withheld(&nine).holds("anything"));
  assert!(!account.holds_personal(&nine));
  assert_eq!(account.personal_reach(&nine), bmo_tool::Reach::default());

  // No account, no person; an account that is no person by number, the same.
  for none in [record(None), record(Some("a1"))] {
    account.renew(&none).await;
    assert!(account.withheld(&none).holds("almanac"));
    assert!(!account.holds_personal(&none));
  }

  // The account service not answering drops what was judged.
  stand.stood.lock().unwrap().down = true;
  stand.stood.lock().unwrap().apps.clear();

  let down = Stand::start().await;
  let lost = down.account();

  lost.renew(&seven).await;
  assert!(!lost.holds_personal(&record(Some("7"))));
}

// The host's declaration, made under its own key: the lines of its file as they stand, and a refusal, which asking
// again does not change, said once.
#[tokio::test]
async fn the_host_declares_its_relations_under_its_own_key_and_stops_at_a_refusal() {
  let stand = Stand::start().await;
  let data = tempfile::tempdir().unwrap();

  std::fs::create_dir_all(data.path().join("env/identity")).unwrap();
  std::fs::write(data.path().join("env/identity/pocket.token"), "pocket-key\n").unwrap();

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());

  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| !stand.stood.lock().unwrap().declared.is_empty()).await;

  let kept = stand.stood.lock().unwrap();
  let sent = &kept.declared[0]["relations"];

  assert_eq!(kept.asked, ["declared by pocket-key"]);
  assert_eq!(sent.as_array().unwrap().len(), bmo_chain::read_designed(RELATIONS).unwrap().len());
  assert!(
    sent
      .as_array()
      .unwrap()
      .iter()
      .all(|line| line["why"].as_str().is_some_and(|why| !why.is_empty()))
  );
}

#[tokio::test]
async fn a_declaration_refused_is_asked_once() {
  let stand = Stand::start().await;
  let data = tempfile::tempdir().unwrap();

  stand.stood.lock().unwrap().declare_status = 400;
  std::fs::create_dir_all(data.path().join("env/identity")).unwrap();
  std::fs::write(data.path().join("env/identity/pocket.token"), "pocket-key\n").unwrap();

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());

  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| !stand.stood.lock().unwrap().declared.is_empty()).await;
  tokio::task::yield_now().await;

  assert_eq!(stand.stood.lock().unwrap().declared.len(), 1);
}

// Yields until the condition holds; each yield lets the stand-in's tasks run.
async fn wait_for(mut done: impl FnMut() -> bool) {
  for _ in 0..2_000 {
    if done() {
      return;
    }

    tokio::task::yield_now().await;
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
  }

  panic!("what was waited for did not happen");
}

// A call an earlier host left running is not refused while the account service does not answer: it waits, and runs
// once it does.
#[tokio::test]
async fn a_call_taken_up_again_waits_for_the_account_service_to_answer() {
  // With no account the capability alone is asked; with one, its person's standing first.
  for account in [None, Some("7")] {
    taken_up_while_the_account_service_is_down(account).await;
  }
}

async fn taken_up_while_the_account_service_is_down(account: Option<&str>) {
  let stand = Stand::start().await;
  let manifest = MANIFEST_TEXT.replacen(
    "hints = { read_only = true }",
    "hints = { read_only = true, idempotent = true }\nends_at_stop = true",
    1,
  );
  let fixture = Fixture::judged_by(&manifest, stand.account());
  let dir = tempfile::tempdir().unwrap();
  let records = Arc::new(Records::load(dir.path()).unwrap());
  let mut session = fixture.session(&["notes.read"], &[]);

  session.owner_account = account.map(str::to_owned);

  let token = records.issue(session).unwrap();
  let (record, _) = records.get(&token).unwrap();

  stand.person("service:pocket", &[MEMBER_READ]);
  stand.stood.lock().unwrap().down = true;
  fixture.kept_call("notes-read_note-1", ("notes/read_note", "tester", 5), json!({ "text": "a" }), None);

  let request = fixture.calls_root().join("use/notes-read_note-1/request.json");
  let kept = std::fs::read_to_string(&request).unwrap();

  std::fs::write(&request, kept.replace("record-of-the-fixture", &record.0)).unwrap();

  let calls = Arc::new(AsyncCalls::new(
    fixture.calls_root(),
    WakeTries {
      first_wait: Duration::from_millis(1),
      ..WakeTries::default()
    },
  ));

  calls.settle(&fixture.host, &records);
  wait_for(|| stand.stood.lock().unwrap().asked.len() >= 3).await;
  assert!(fixture.handed().is_empty());
  assert_eq!(calls.one("notes-read_note-1").unwrap()["state"], "running");

  stand.stood.lock().unwrap().down = false;
  wait_for(|| calls.one("notes-read_note-1").unwrap()["state"] != "running").await;

  assert_eq!(calls.one("notes-read_note-1").unwrap()["state"], "done");
  assert_eq!(fixture.handed().len(), 1);
}

// The file of the host's own relations: each line one the account service takes from a unit, inside the unit's own
// namespace, its subject a service, everyone, every person, the platform or an object, and none by number.
#[test]
fn the_declaration_reads_and_every_object_stands_in_the_hosts_namespace_and_every_subject_is_of_a_taken_kind()
 {
  let lines = bmo_chain::read_designed(RELATIONS).unwrap();

  assert!(!lines.is_empty());

  for line in &lines {
    assert!(line.object.starts_with("pocket/"), "{} is outside the namespace", line.object);
    assert!(!line.why.trim().is_empty(), "{} {} has no why", line.relation, line.object);
    assert!(
      line.subject.starts_with("service:")
        || line.subject.contains('/')
        || matches!(line.subject.as_str(), "public:anyone" | "user:*" | "system:root"),
      "{} is no subject a declaration takes",
      line.subject
    );
    assert!(
      ["owner", "editor", "viewer", "member", "admin", "act_for"].contains(&line.relation.as_str()),
      "{}",
      line.relation
    );

    if line.object.ends_with(":*") {
      assert!(
        ["viewer", "editor", "member", "act_for"].contains(&line.relation.as_str()),
        "{}",
        line.object
      );
    }
  }

  assert!(bmo_chain::opens_to_anyone(&lines, "viewer", "pocket/toolbook:shared"));
  assert!(!bmo_chain::opens_to_anyone(&lines, "viewer", "pocket/host:root"));
}

// One line missing stops every attached service that asks for it at once.
#[test]
fn every_right_an_attached_service_may_ask_for_is_open() {
  let lines = bmo_chain::read_designed(RELATIONS).unwrap();

  let (relation, object) = ("editor", "pocket/host:root");
  assert!(
    lines
      .iter()
      .any(|line| line.subject == "service:?" && line.relation == relation && line.object == object),
    "{relation} {object} is not open"
  );
}

// A put writes its tool's service as a member of each capability, and a personal put its owner as the owner of their
// tools, under the unit's own key.
#[tokio::test(flavor = "multi_thread")]
async fn a_put_writes_the_capabilities_of_its_service_and_a_personal_put_its_owner() {
  use mcp_host::install::{Put, put, put_owned};
  use mcp_host::registry::Registry;

  let stand = Stand::start().await;
  let scratch = tempfile::tempdir().unwrap();
  let registry = Registry::of(&scratch.path().join("data"));
  let tool = scratch.path().join("tool");

  std::fs::create_dir_all(&tool).unwrap();
  std::fs::write(
    tool.join("tool.toml"),
    "[tool]\nname = \"gardener\"\nprotocol = 1\nrun = [\"true\"]\n\n[[entry]]\nnamespace = \"plot\"\nname = \"tend\"\ndescription = \"Tends.\"\ninput = \"in.json\"\ncapabilities = [\"plot.tend\"]\n",
  )
  .unwrap();
  std::fs::write(tool.join("in.json"), r#"{ "type": "object" }"#).unwrap();

  let chain = stand.chain();
  let asked = Put {
    tool: tool.display().to_string(),
    allow: vec!["plot.tend".to_owned()],
    service: Some("agent-a".to_owned()),
    chain: chain.clone(),
    ..Put::default()
  };
  let mut said = Vec::new();

  put(&registry, &asked, &mut said).unwrap();

  let writes = stand.stood.lock().unwrap().writes.clone();

  assert_eq!(
    writes,
    [(
      "PUT".to_owned(),
      json!({ "subject": "service:agent-a", "relation": "member", "object": "pocket/capability:plot.tend" }),
      Some("own-key".to_owned())
    )]
  );

  // A tool put by hand is the host's own.
  let by_hand_tool = scratch.path().join("weeder");

  std::fs::create_dir_all(&by_hand_tool).unwrap();
  std::fs::write(
    by_hand_tool.join("tool.toml"),
    "[tool]\nname = \"weeder\"\nprotocol = 1\nrun = [\"true\"]\n\n[[entry]]\nnamespace = \"plot\"\nname = \"weed\"\ndescription = \"Weeds.\"\ninput = \"in.json\"\ncapabilities = [\"plot.tend\"]\n",
  )
  .unwrap();
  std::fs::write(by_hand_tool.join("in.json"), r#"{ "type": "object" }"#).unwrap();

  let by_hand = Put {
    tool: by_hand_tool.display().to_string(),
    service: None,
    ..asked
  };

  put(&registry, &by_hand, &mut said).unwrap();
  assert_eq!(stand.stood.lock().unwrap().writes[1].1["subject"], "service:pocket");

  // A personal put writes the owner's relation before it places anything; one refused places nothing.
  let personal = scratch.path().join("mine");

  std::fs::create_dir_all(&personal).unwrap();
  std::fs::write(
    personal.join("tool.toml"),
    "[tool]\nname = \"weekly\"\nprotocol = 1\nrun = [\"./weekly\"]\n\n[[entry]]\nnamespace = \"my\"\nname = \"weekly_summary\"\ndescription = \"Sums.\"\ninput = \"in.json\"\ncapabilities = [\"my.own\"]\n",
  )
  .unwrap();
  std::fs::write(personal.join("in.json"), r#"{ "type": "object" }"#).unwrap();
  put_owned(&registry, "7", &personal, (Some("v1"), None), &chain, &mut said).unwrap();

  let last = stand.stood.lock().unwrap().writes.last().unwrap().clone();

  assert_eq!(
    last.1,
    json!({ "subject": "user:7", "relation": "owner", "object": "pocket/personal:7" })
  );

  let unnamed = Chain {
    address: String::new(),
    ..chain
  };
  let refused = put_owned(&registry, "8", &personal, (Some("v1"), None), &unnamed, &mut said).unwrap_err();

  assert!(refused.contains("no account service is named"), "{refused}");
  assert!(registry.owned("8").get("weekly").is_none());
}

#[tokio::test]
async fn the_control_socket_answers_a_call_with_no_token_as_it_did() {
  let stand = Stand::start().await;
  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));
  let answer = request(&socket, Method::GET, "/health", None, None).await.unwrap();

  assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
}

const MEMBER_READ: (&str, &str) = ("member", "pocket/capability:notes.read");

// "the capability rows that are written are what the host checks": a call of a tool whose service holds no row for a
// capability the call needs is refused and the tool is not run; with the row it passes; and each capability the call
// needs is asked, so the row of another does not stand in for it.
#[tokio::test]
async fn a_call_is_refused_where_the_tools_service_holds_no_row_for_its_capability() {
  let stand = Stand::start().await;
  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let session = fixture.session(&["notes.read", "notes.write"], &["notes.keep"]);
  let host = &fixture.host;
  let read = host.find(&session, "notes", "read_note").unwrap();
  let write = host.find(&session, "notes", "write_note").unwrap();

  match host.attempt(&read, &session, json!({ "text": "a" })).await {
    Err(Refusal::Unheld(why)) => assert!(why.contains("pocket/capability:notes.read"), "{why}"),
    other => panic!("a call with no row ran: {other:?}"),
  }

  assert!(fixture.handed().is_empty());

  // The row of the capability stands: the read passes, the write, whose capability has no row, is still refused.
  stand.person("service:pocket", &[MEMBER_READ]);

  let answered = host.attempt(&read, &session, json!({ "text": "a" })).await.unwrap();

  assert_eq!(answered["content"][0]["text"], "noted:a");
  assert!(matches!(
    host.attempt(&write, &session, json!({ "text": "b" })).await,
    Err(Refusal::Unheld(_))
  ));
  assert_eq!(fixture.handed().len(), 1);
  assert!(
    stand
      .stood
      .lock()
      .unwrap()
      .asked
      .contains(&r#"relation "service:pocket" "member" "pocket/capability:notes.write""#.to_owned())
  );

  // An entry that names no capability needs no row.
  let system = host.find_full(&session, "notes/broken", true).unwrap();

  assert!(!matches!(
    host.attempt(&system, &session, json!({ "text": "c" })).await,
    Err(Refusal::Unheld(_))
  ));
}

// The same over the control socket: 403, the tool not run, and the row lets the call through.
#[tokio::test]
async fn the_control_socket_refuses_a_call_with_no_capability_row_and_serves_it_with_the_row() {
  let stand = Stand::start().await;
  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let socket = fixture.serve(Arc::new(mcp_host::schedule::Schedules::default()));
  let issued = Pocket::at(&socket, ISSUER).issue(&issuing(None)).await.unwrap();
  let session = Pocket::at(&socket, &issued.token);
  let call = ToolCallRequest {
    namespace: "notes".to_owned(),
    name: "read_note".to_owned(),
    input: serde_json::from_value(json!({ "text": "a" })).unwrap(),
  };

  assert_eq!(code(session.call(&call).await), (StatusCode::FORBIDDEN, ErrorCode::Forbidden));
  assert!(fixture.handed().is_empty());

  stand.person("service:pocket", &[MEMBER_READ]);
  assert_eq!(session.call(&call).await.unwrap().result.content.len(), 1);
}

// "the account service down refuses": never a call let through where the row cannot be asked.
#[tokio::test]
async fn a_call_is_refused_where_the_account_service_does_not_answer() {
  let stand = Stand::start().await;

  stand.person("service:pocket", &[MEMBER_READ]);
  stand.stood.lock().unwrap().down = true;

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());
  let session = fixture.session(&["notes.read"], &[]);
  let read = fixture.host.find(&session, "notes", "read_note").unwrap();

  match fixture.host.attempt(&read, &session, json!({ "text": "a" })).await {
    Err(Refusal::Unheld(why)) => assert!(why.contains("not judged"), "{why}"),
    other => panic!("a call ran with the account service down: {other:?}"),
  }

  assert!(fixture.handed().is_empty());

  // An account service no address names is the same: console mode, nothing to ask.
  let unnamed = Account::reaching(Chain {
    address: String::new(),
    ..stand.chain()
  });
  let fixture = Fixture::judged_by(MANIFEST_TEXT, unnamed);
  let read = fixture.host.find(&session, "notes", "read_note").unwrap();

  assert!(matches!(
    fixture.host.attempt(&read, &session, json!({ "text": "a" })).await,
    Err(Refusal::Unheld(_))
  ));
}

// Standalone mode asks nothing: a call passes with no account service standing.
#[tokio::test]
async fn a_call_asks_nothing_in_standalone_mode() {
  let fixture = Fixture::new();
  let session = fixture.session(&["notes.read"], &[]);
  let read = fixture.host.find(&session, "notes", "read_note").unwrap();

  assert!(fixture.host.attempt(&read, &session, json!({ "text": "a" })).await.is_ok());

  let standalone = Fixture::judged_by(MANIFEST_TEXT, Account::reaching(Chain::standalone()));
  let read = standalone.host.find(&session, "notes", "read_note").unwrap();

  assert!(standalone.host.attempt(&read, &session, json!({ "text": "a" })).await.is_ok());
}

// A tool is asked for under the service it is registered for, and the host's own where it names none or names
// what the account service cannot hold.
#[test]
fn a_tools_capabilities_are_asked_of_its_service() {
  assert_eq!(capability_subject(Some("agent-a")), "service:agent-a");
  assert_eq!(capability_subject(None), "service:pocket");
  assert_eq!(capability_subject(Some("Agent A")), "service:pocket");
  assert_eq!(capability_subject(Some("")), "service:pocket");
}

// What a put wrote is what a call asks: the rows the start writes for what is registered already are the rows a call
// of it is asked for.
#[tokio::test(flavor = "multi_thread")]
async fn the_rows_written_at_the_start_are_the_rows_a_call_is_asked_for() {
  let stand = Stand::start().await;
  let data = tempfile::tempdir().unwrap();

  std::fs::create_dir_all(data.path().join("env/identity")).unwrap();
  std::fs::write(data.path().join("env/identity/pocket.token"), "pocket-key\n").unwrap();

  let fixture = Fixture::judged_by(MANIFEST_TEXT, stand.account());

  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| stand.stood.lock().unwrap().writes.len() >= 2).await;

  let written: Vec<(String, String)> = stand
    .stood
    .lock()
    .unwrap()
    .writes
    .iter()
    .map(|(_, line, _)| {
      (
        line["subject"].as_str().unwrap().to_owned(),
        line["object"].as_str().unwrap().to_owned(),
      )
    })
    .collect();

  for capability in ["notes.read", "notes.write"] {
    assert!(written.contains(&("service:pocket".to_owned(), format!("pocket/capability:{capability}"))));
  }
}

// A registered external server is a tool of its service too: its registration writes the rows its calls are asked for.
#[tokio::test(flavor = "multi_thread")]
async fn a_registered_external_server_writes_its_capabilities_for_its_service() {
  use mcp_host::install::{Put, register_server};
  use mcp_host::registry::Registry;

  let stand = Stand::start().await;
  let scratch = tempfile::tempdir().unwrap();
  let registry = Registry::of(&scratch.path().join("data"));
  let file = scratch.path().join("server.toml");

  std::fs::write(
    &file,
    "name = \"outer\"\nnamespace = \"outer\"\ncapabilities = [\"outer.use\"]\n\n[stdio]\ncommand = [\"true\"]\n",
  )
  .unwrap();

  let asked = Put {
    tool: file.display().to_string(),
    allow: vec!["outer.use".to_owned()],
    service: Some("agent-a".to_owned()),
    chain: stand.chain(),
    ..Put::default()
  };

  register_server(&registry, &asked, &mut Vec::new()).unwrap();

  assert_eq!(
    stand.stood.lock().unwrap().writes[0].1,
    json!({ "subject": "service:agent-a", "relation": "member", "object": "pocket/capability:outer.use" })
  );
}

// The pause is a pace the test sets, so no test waits on the account service's real pause.
const QUICK: Pace = Pace {
  first: std::time::Duration::from_millis(1),
  longest: std::time::Duration::from_millis(4),
};

// A pace that never comes round within a test: only a call writes what is owed.
const NEVER: Pace = Pace {
  first: std::time::Duration::from_secs(3_600),
  longest: std::time::Duration::from_secs(3_600),
};

fn identity() -> tempfile::TempDir {
  let data = tempfile::tempdir().unwrap();

  std::fs::create_dir_all(data.path().join("env/identity")).unwrap();
  std::fs::write(data.path().join("env/identity/pocket.token"), "pocket-key\n").unwrap();
  data
}

// "a row that could not be written stays owed": a put made while the account service is down, the running host reading
// the tool into its catalogue; the account service answers, and the host's own task writes the row, with no restart,
// and the tool's call passes.
#[tokio::test(flavor = "multi_thread")]
async fn a_row_a_put_could_not_write_is_written_by_the_running_host_once_the_service_answers() {
  use mcp_host::install::{Put, put};
  use mcp_host::placed::Placed;
  use mcp_host::registry::Registry;

  let stand = Stand::start().await;
  let data = identity();
  let scratch = tempfile::tempdir().unwrap();
  let sockets = tempfile::Builder::new().prefix("ct").tempdir_in("/tmp").unwrap();
  let registry = Registry::of(&scratch.path().join("data"));
  let tool = scratch.path().join("almanac");

  stand.stood.lock().unwrap().down = true;
  std::fs::create_dir_all(&tool).unwrap();
  std::fs::write(tool.join("tool.toml"), MANIFEST_TEXT).unwrap();
  std::fs::write(tool.join("note.json"), SCHEMA).unwrap();
  std::fs::write(tool.join("almanac.py"), SCRIPT).unwrap();

  // The host runs, serving nothing yet.
  let placed = Placed::new(None, sockets.path().to_owned()).registered(registry.clone());

  placed.reread();

  let host = Arc::new(Host {
    placed: Arc::new(placed),
    pass_env: Vec::new(),
    drain: mcp_host::drain::Drain::default(),
    upstreams: Default::default(),
    earlier: mcp_host::standing::Earlier::default(),
    account: Account::paced(stand.chain(), QUICK),
  });

  host.account.declare(data.path(), host.clone());

  // The put, which is a process of its own, finds the account service down: the tool stands, its row does not.
  let asked = Put {
    tool: tool.display().to_string(),
    allow: vec!["notes.read".to_owned(), "notes.write".to_owned(), "notes.keep".to_owned()],
    service: Some("agent-a".to_owned()),
    chain: stand.chain(),
    ..Put::default()
  };
  let mut said = Vec::new();

  put(&registry, &asked, &mut said).unwrap();
  assert!(said.iter().any(|line| line.contains("is not on the account service")), "{said:?}");
  assert!(stand.stood.lock().unwrap().writes.is_empty());

  // The host reads the tool as it watches the registry, and its call is refused: the row is owed.
  host.placed.reread();

  let session = Session {
    holder_name: "tester".to_owned(),
    namespaces: ["notes".to_owned()].into(),
    capabilities: ["notes.read".to_owned()].into(),
    ..Session::default()
  };
  let read = host.find(&session, "notes", "read_note").unwrap();

  assert!(matches!(
    host.attempt(&read, &session, json!({ "text": "a" })).await,
    Err(Refusal::Unheld(_))
  ));
  wait_for(|| stand.stood.lock().unwrap().tried >= 3 && host.account.owes() > 0).await;

  // The account service answers: nothing but the host's task writes the rows.
  stand.stood.lock().unwrap().down = false;
  wait_for(|| host.account.owes() == 0).await;

  let kept = stand.stood.lock().unwrap().writes.clone();

  assert!(kept.iter().all(|(_, _, key)| key.as_deref() == Some("own-key")));
  assert!(
    kept
      .iter()
      .any(|(_, line, _)| *line
        == json!({ "subject": "service:agent-a", "relation": "member", "object": "pocket/capability:notes.read" }))
  );

  let answered = host.attempt(&read, &session, json!({ "text": "a" })).await.unwrap();

  assert_eq!(answered["content"][0]["text"], "noted:a");
}

// The rows of what is placed at the start, written while the account service is down, are written when it answers.
#[tokio::test(flavor = "multi_thread")]
async fn the_rows_the_start_could_not_write_are_written_when_the_service_answers() {
  let stand = Stand::start().await;
  let data = identity();
  let fixture = Fixture::judged_by(MANIFEST_TEXT, Account::paced(stand.chain(), QUICK));

  stand.stood.lock().unwrap().down = true;
  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| stand.stood.lock().unwrap().tried >= 4).await;
  assert!(stand.stood.lock().unwrap().writes.is_empty());
  assert_eq!(fixture.host.account.owes(), 2);

  stand.stood.lock().unwrap().down = false;
  wait_for(|| fixture.host.account.owes() == 0).await;

  let session = fixture.session(&["notes.read", "notes.write"], &["notes.keep"]);
  let write = fixture.host.find(&session, "notes", "write_note").unwrap();

  assert!(fixture.host.attempt(&write, &session, json!({ "text": "b" })).await.is_ok());
}

// A call whose row is owed writes the owed rows once before it refuses, so a tool is not refused for the pause's sake.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_row_is_owed_writes_the_owed_rows_before_it_refuses() {
  let stand = Stand::start().await;
  let data = identity();
  let fixture = Fixture::judged_by(MANIFEST_TEXT, Account::paced(stand.chain(), NEVER));
  let session = fixture.session(&["notes.read", "notes.write"], &["notes.keep"]);
  let read = fixture.host.find(&session, "notes", "read_note").unwrap();

  stand.stood.lock().unwrap().down = true;
  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| stand.stood.lock().unwrap().tried >= 2).await;

  // Still down: refused, and the rows stay owed.
  assert!(matches!(
    fixture.host.attempt(&read, &session, json!({ "text": "a" })).await,
    Err(Refusal::Unheld(_))
  ));
  assert_eq!(fixture.host.account.owes(), 2);

  // Answering again, with the task's next pass an hour off: the call itself writes them.
  stand.stood.lock().unwrap().down = false;

  assert_eq!(
    fixture.host.attempt(&read, &session, json!({ "text": "a" })).await.unwrap()["content"][0]["text"],
    "noted:a"
  );
  assert_eq!(fixture.host.account.owes(), 0);
  assert_eq!(stand.stood.lock().unwrap().writes.len(), 2);
}

// A row the account service refuses for good is said once and dropped: it is asked no more, by the task or by a call,
// and the call stays refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_row_the_account_service_refuses_is_dropped_and_asked_no_more() {
  let stand = Stand::start().await;
  let data = identity();
  let fixture = Fixture::judged_by(MANIFEST_TEXT, Account::paced(stand.chain(), QUICK));
  let session = fixture.session(&["notes.read"], &[]);
  let read = fixture.host.find(&session, "notes", "read_note").unwrap();

  stand.stood.lock().unwrap().write_status = 400;
  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| fixture.host.account.owes() == 0 && stand.stood.lock().unwrap().tried >= 2).await;

  let tried = stand.stood.lock().unwrap().tried;

  assert_eq!(tried, 2);
  assert!(matches!(
    fixture.host.attempt(&read, &session, json!({ "text": "a" })).await,
    Err(Refusal::Unheld(_))
  ));
  assert_eq!(stand.stood.lock().unwrap().tried, tried);

  // A refusal for now is not one for good: it is asked again.
  let stand = Stand::start().await;
  let fixture = Fixture::judged_by(MANIFEST_TEXT, Account::paced(stand.chain(), QUICK));

  stand.stood.lock().unwrap().write_status = 429;
  fixture.host.account.declare(data.path(), fixture.host.clone());
  wait_for(|| stand.stood.lock().unwrap().tried >= 6).await;
  assert_eq!(fixture.host.account.owes(), 2);
}

// The pause doubles to its bound and no further, and never falls below the first.
#[test]
fn the_pause_doubles_to_its_bound() {
  use std::time::Duration;

  let pace = Pace::default();
  let mut pause = pace.first;
  let mut seen = Vec::new();

  for _ in 0..6 {
    pause = pace.after_failure(pause);
    seen.push(pause.as_secs());
  }

  assert_eq!(seen, [10, 20, 40, 60, 60, 60]);

  let odd = Pace {
    first: Duration::from_secs(8),
    longest: Duration::from_secs(2),
  };

  assert_eq!(odd.after_failure(Duration::from_secs(8)), Duration::from_secs(8));
}
