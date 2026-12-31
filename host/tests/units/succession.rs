//! The apps of an account deleted for good (docs/catalogue.md, 「When an account or a company is deleted for good」),
//! over the catalogue's stand-in account service.

use std::sync::Arc;
use std::time::Duration;

use bmo_pocket_client::transport::request_with;
use http_body_util::Empty;
use hyper::body::Bytes;
use hyper::{Method, Request, StatusCode};
use mcp_host::account::Account;
use mcp_host::catalogue::{self, Catalogue, receiver};
use mcp_host::owed::Pace;
use mcp_host::schedule::Schedules;
use serde_json::{Value, json};

use super::catalogue_service::{StandIn, called, ready, share};
use super::console::{face, send};
use super::fixture::{CONSOLE, Fixture};

/// A company unit as the account service answers it: its heads and those of its members who left.
fn company(stand: &StandIn, status: u16, heads: &[&str], left: &[&str]) {
  let said = (status, json!({ "heads": heads, "left": left }));

  stand.stood.lock().unwrap().units.insert("1".to_owned(), said);
}

fn account(stand: &StandIn, account: &str, status: u16, code: &str) {
  let said = (status, json!({ "code": code }));

  stand.stood.lock().unwrap().users.insert(account.to_owned(), said);
}

// A head who stands in unit 3, below the company, and has left.
fn left_from_below(stand: &StandIn, head: &str) {
  let mut stood = stand.stood.lock().unwrap();

  stood.users.insert(head.to_owned(), (200, json!({ "unit": { "id": 3 } })));
  stood.units.insert("3".to_owned(), (200, json!({ "left": [head] })));
}

fn owner(fixture: &Fixture, id: &str) -> String {
  Catalogue::of(&fixture.data_root(), "1").unwrap().get(id).unwrap().owner
}

async fn deleted(port: u16, account: &str) -> StatusCode {
  let asked = Request::builder()
    .method(Method::DELETE)
    .uri(format!("/accounts/{account}"))
    .header("host", "127.0.0.1")
    .header("authorization", format!("Bearer {CONSOLE}"))
    .header("owner-role", "administrator")
    .body(Empty::<Bytes>::new())
    .unwrap();

  send(port, asked).await.status
}

// The app of person 10, installed by persons 10 and 20, and seen by person 10.
fn installed(fixture: &Fixture) -> String {
  let id = share(&fixture.data_root(), json!([{ "company": true }]));
  let catalogue = Catalogue::of(&fixture.data_root(), "1").unwrap();

  for person in ["10", "20"] {
    catalogue::install(&catalogue, &id, person, "1.0.0", "self").unwrap();
  }

  catalogue.seen("10").unwrap();
  id
}

fn holders(fixture: &Fixture, id: &str) -> Vec<String> {
  Catalogue::of(&fixture.data_root(), "1")
    .unwrap()
    .get(id)
    .unwrap()
    .installs
    .into_keys()
    .collect()
}

#[tokio::test]
async fn a_deleted_accounts_app_passes_to_the_companys_first_head_and_other_copies_stand() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let id = installed(&fixture);
  let (_, port) = fixture.serve_with_console(face());

  company(&stand, 200, &["10", "50", "55", "70"], &["50"]);
  left_from_below(&stand, "55");

  assert_eq!(deleted(port, "10").await, StatusCode::OK);
  assert_eq!(owner(&fixture, &id), "70");
  assert_eq!(holders(&fixture, &id), ["20"]);
  assert!(stand.stood.lock().unwrap().written.contains(&("PUT".to_owned(), "user:70".to_owned())));
}

#[tokio::test]
async fn an_account_service_that_does_not_answer_fails_the_deletion_and_takes_nothing() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let id = installed(&fixture);
  let (_, port) = fixture.serve_with_console(face());

  company(&stand, 500, &["70"], &[]);

  assert!(!deleted(port, "10").await.is_success());
  assert_eq!(owner(&fixture, &id), "10");
  assert_eq!(holders(&fixture, &id), ["10", "20"]);
  assert!(Catalogue::of(&fixture.data_root(), "1").unwrap().seen_at("10").is_some());
}

#[tokio::test]
async fn an_app_no_head_can_take_stands_with_no_owner_until_a_listing_finds_one() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let id = installed(&fixture);
  let (socket, port) = fixture.serve_with_console(face());

  company(&stand, 200, &[], &[]);

  assert_eq!(deleted(port, "10").await, StatusCode::OK);
  assert_eq!(owner(&fixture, &id), "");

  company(&stand, 200, &["70"], &[]);

  let (_, listed) = called(&socket, Method::GET, "/catalogue/20", "console-key", "20").await;

  assert_eq!(listed["apps"][0]["owner"], "70", "{listed}");
  assert_eq!(owner(&fixture, &id), "70");
}

#[tokio::test]
async fn whoever_sets_the_listing_withdraws_an_app_passed_on_and_no_other_persons_app() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let id = share(&fixture.data_root(), json!([{ "company": true }]));
  let socket = fixture.serve(Arc::new(Schedules::default()));
  let withdraw = format!("/catalogue/80/apps/{id}/withdraw");
  let asked = async || called(&socket, Method::POST, &withdraw, "console-key", "80").await;
  let text = format!("/catalogue/80/apps/{id}/text");
  let edit = json!({ "locale": "en", "title": "Weekly notes", "description": "A week in one page." });

  stand.hold("user:80", "editor", &format!("pocket/plugin:1-{id}"));

  stand.stood.lock().unwrap().editable = vec![format!("pocket/plugin:1-{id}")];

  assert_eq!(asked().await.0, 403);

  catalogue::pass(&Catalogue::of(&fixture.data_root(), "1").unwrap(), "10", "70").unwrap();
  let edited =
    request_with(&socket, Method::POST, &text, Some("console-key"), Some(&edit), &[("owner-key", "80")])
      .await
      .unwrap();

  assert_eq!(edited.status, StatusCode::OK);

  let (status, said) = asked().await;

  assert_eq!(status, 200, "{said}");
  assert_ne!(said["withdrawn"], Value::Null, "{said}");
}

#[tokio::test]
async fn a_refused_owner_is_not_written_again_at_the_next_listing() {
  let stand = StandIn::start().await;
  let fixture = ready(&stand).await;
  let socket = fixture.serve(Arc::new(Schedules::default()));

  share(&fixture.data_root(), json!([{ "company": true }]));
  stand.stood.lock().unwrap().refuses_writes = true;

  for _ in 0..2 {
    called(&socket, Method::GET, "/catalogue/20", "console-key", "20").await;
  }

  assert_eq!(stand.stood.lock().unwrap().written, [("PUT".to_owned(), "user:10".to_owned())]);
}

// A host that is starting over the app of person 10, asking again every few milliseconds.
fn starting(stand: &StandIn) -> (Fixture, String) {
  let pace = Pace {
    first: Duration::from_millis(5),
    longest: Duration::from_millis(20),
  };
  let fixture = Fixture::rooted(Account::paced(stand.chain(), pace));
  let root = fixture.data_root();

  std::fs::create_dir_all(root.join("tool-host")).unwrap();
  receiver::keep(
    &root,
    &bmo_pocket_client::catalogue::ItemReceiver {
      address: "http://127.0.0.1:4100".to_owned(),
    },
  )
  .unwrap();
  let id = share(&root, json!([{ "company": true }]));

  company(stand, 200, &["70"], &[]);
  (fixture, id)
}

async fn until(what: &str, holds: impl Fn() -> bool) {
  let waited = tokio::time::timeout(Duration::from_secs(20), async {
    while !holds() {
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  });

  assert!(waited.await.is_ok(), "{what}");
}

#[tokio::test]
async fn a_starting_host_passes_an_app_only_once_the_account_service_names_no_such_user() {
  let stand = StandIn::start().await;

  account(&stand, "10", 404, "not-found");

  let (fixture, id) = starting(&stand);
  let asked = || stand.stood.lock().unwrap().accounts_asked;

  fixture.host.account.declare(&fixture.data_root(), fixture.host.clone());
  until("a 404 of no code is asked again", || asked() >= 2).await;
  assert_eq!(owner(&fixture, &id), "10");

  account(&stand, "10", 500, "failed");
  let before = asked();

  until("a failure is asked again", || asked() >= before + 2).await;
  assert_eq!(owner(&fixture, &id), "10");

  account(&stand, "10", 404, "no-such-user");
  until("the app passed", || owner(&fixture, &id) == "70").await;
  until("the new owner was written", || {
    stand.stood.lock().unwrap().written.contains(&("PUT".to_owned(), "user:70".to_owned()))
  })
  .await;
}
