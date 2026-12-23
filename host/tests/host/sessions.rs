//! Tool sessions: what a record opens, who may issue one, and how one ends.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{
  CARRIED, FILED, Scratch, book, called, control, issue, issued_ask, listed, place_filer, place_readers,
  place_readings, record, rpc, rpc_on, shown, text, through,
};

#[tokio::test]
async fn two_sessions_each_hand_their_own_variables_and_labels_through_one_host() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let one = issue(
    &host,
    &record(
      &["garden.read", "desk.read"],
      json!({ "variables": { "PLOT": "left" }, "labels": { "desk": "left-desk.json" } }),
    ),
  )
  .await;
  let other = issue(
    &host,
    &record(
      &["garden.read", "desk.read"],
      json!({ "variables": { "PLOT": "right" }, "labels": { "desk": "right-desk.json" } }),
    ),
  )
  .await;

  assert_eq!(
    text(&called(&host, &one, "garden", "plant_search", json!({ "text": "plot" })).await),
    "plot/left  left"
  );
  assert_eq!(
    text(&called(&host, &other, "garden", "plant_search", json!({ "text": "plot" })).await),
    "plot/right  right"
  );

  let owed = text(&called(&host, &one, "desk", "desk_owed", json!({})).await);

  assert!(owed.contains("left-desk.json") && !owed.contains("right-desk.json"), "{owed}");
}

// A variables file is read afresh at every call and laid over the record's own variables.
#[tokio::test]
async fn a_records_variables_file_is_read_at_every_call_over_its_variables() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let file = scratch.data.path().join("variables.json");
  let token = issue(
    &host,
    &record(&["garden.read"], json!({ "variables": { "PLOT": "own" }, "variablesFile": file })),
  )
  .await;
  let plot = || async { text(&called(&host, &token, "garden", "plant_get", json!({})).await) };

  assert_eq!(plot().await, "plot/own  own");

  fs::write(&file, json!({ "PLOT": "moved" }).to_string()).unwrap();
  assert_eq!(plot().await, "plot/moved  moved");

  fs::write(&file, json!({ "PLOT": "again" }).to_string()).unwrap();
  assert_eq!(plot().await, "plot/again  again");
}

#[tokio::test]
async fn a_session_is_shown_and_may_call_only_what_its_namespaces_and_capabilities_open() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "variables": { "PLOT": "only" } }))).await;

  // The booked one of the four is the toolbook's to list.
  assert_eq!(listed(&host, &token, "garden").await, ["plant_get", "plant_impact", "plant_search"]);
  assert!(listed(&host, &token, "desk").await.is_empty());

  assert!(!text(&called(&host, &token, "garden", "plant_list", json!({})).await).is_empty());

  let refused = called(&host, &token, "garden", "queue_list", json!({})).await;

  assert_eq!(refused["error"]["code"], -32602);
  assert_eq!(refused["error"]["message"], "Tool queue_list not found");

  // A record not naming a namespace reaches nothing of it, though it holds the capability.
  let elsewhere =
    issue(&host, &record(&["garden.read", "desk.read"], json!({ "namespaces": ["desk"] }))).await;

  assert_eq!(
    rpc(&host, Some(&elsewhere), "garden", "tools/list", json!({})).await.0,
    StatusCode::NOT_FOUND
  );
  assert!(!book(&host, &elsewhere).await.contains("garden/"));
}

// "An entry is resident for a session where its record's `shown` names it" (docs/toolbook.md, 「Which tools are
// resident」): a gardener's record names three garden entries, and a seeker's names none.
#[tokio::test]
async fn a_placed_entry_is_listed_where_its_sessions_record_shows_it_and_booked_where_it_does_not() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let on = |holder: &str| {
    record(&["garden.read"], json!({ "holderName": holder, "variables": { "PLOT": "beds" } }))
  };
  let gardener = issue(&host, &on("gardener")).await;
  let seeker = issue(&host, &on("seeker")).await;

  assert_eq!(listed(&host, &gardener, "garden").await, ["plant_get", "plant_impact", "plant_search"]);
  assert!(!book(&host, &gardener).await.contains("garden/plant_search"));
  assert!(listed(&host, &seeker, "garden").await.is_empty());

  let booked = book(&host, &seeker).await;

  for entry in ["plant_get", "plant_impact", "plant_list", "plant_search"] {
    assert!(
      booked.lines().any(|line| line.starts_with(&format!("garden/{entry} · call — "))),
      "{booked}"
    );
  }

  assert_eq!(
    text(&through(&host, &seeker, "call", "garden/plant_search", json!({ "text": "beds" })).await),
    "plot/beds  beds"
  );
  assert_eq!(
    text(&called(&host, &gardener, "garden", "plant_search", json!({ "text": "beds" })).await),
    "plot/beds  beds"
  );
}

#[tokio::test]
async fn a_request_with_no_token_an_unknown_one_the_issuers_or_an_unknown_namespace_is_turned_away() {
  let scratch = Scratch::new();
  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({}))).await;

  assert_eq!(rpc(&host, None, "garden", "tools/list", json!({})).await.0, StatusCode::UNAUTHORIZED);
  assert_eq!(
    rpc(&host, Some("nope"), "garden", "tools/list", json!({})).await.0,
    StatusCode::UNAUTHORIZED
  );
  assert_eq!(
    rpc(&host, Some(&host.issuer), "garden", "tools/list", json!({})).await.0,
    StatusCode::UNAUTHORIZED
  );
  assert_eq!(
    rpc(&host, Some(&token), "plants", "tools/list", json!({})).await.0,
    StatusCode::NOT_FOUND
  );
}

// The issuer token alone issues and revokes (docs/mcp-host.md, 「Tokens」): a record that is not one is refused
// where it is issued, and a session's own token issues nothing.
#[tokio::test]
async fn the_issuer_token_alone_issues_and_a_record_that_is_not_one_is_refused() {
  let scratch = Scratch::new();
  let host = scratch.start();
  let malformed = control(
    &host,
    Method::POST,
    "/tool-sessions",
    Some(&host.issuer),
    Some(&json!({ "holderName": "gardener", "scope": 5 })),
  )
  .await;

  assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
  assert_eq!(malformed.json().unwrap()["code"], "bad-request");

  let asked = record(&["garden.read"], json!({ "ttlMs": 60_000 }));
  let answered = control(&host, Method::POST, "/tool-sessions", Some(&host.issuer), Some(&asked)).await;
  let session = answered.json().unwrap();

  assert_eq!(answered.status, StatusCode::CREATED);
  assert_eq!(session["holderName"], "gardener");
  assert_eq!(session["expiresAt"], session["createdAt"].as_u64().unwrap() + 60_000);

  let own = session["token"].as_str().unwrap();
  let widened = control(&host, Method::POST, "/tool-sessions", Some(own), Some(&asked)).await;

  assert_eq!(widened.status, StatusCode::FORBIDDEN);
  assert_eq!(widened.json().unwrap()["code"], "forbidden");
  assert_eq!(
    control(&host, Method::POST, "/tool-sessions", None, Some(&asked)).await.status,
    StatusCode::UNAUTHORIZED
  );
}

#[tokio::test]
async fn a_revoked_token_and_a_lapsed_session_reach_nothing_and_leave_no_record() {
  let scratch = Scratch::new();
  let host = scratch.start();
  let revoked = issue(&host, &record(&["garden.read"], json!({}))).await;
  let lapsed = issue(&host, &record(&["garden.read"], json!({ "ttlMs": 1 }))).await;
  let sessions = scratch.data.path().join("tool-host/sessions");
  let revoke = |token: String| {
    let host = &host;

    async move {
      control(host, Method::DELETE, &format!("/tool-sessions/{token}"), Some(&host.issuer), None)
        .await
        .status
    }
  };

  assert_eq!(fs::read_dir(&sessions).unwrap().count(), 2);
  assert_eq!(revoke(revoked.clone()).await, StatusCode::NO_CONTENT);
  assert_eq!(revoke(revoked.clone()).await, StatusCode::NOT_FOUND);
  assert_eq!(
    rpc(&host, Some(&revoked), "garden", "tools/list", json!({})).await.0,
    StatusCode::UNAUTHORIZED
  );

  tokio::time::sleep(Duration::from_millis(5)).await;

  assert_eq!(
    rpc(&host, Some(&lapsed), "garden", "tools/list", json!({})).await.0,
    StatusCode::UNAUTHORIZED
  );
  assert_eq!(fs::read_dir(&sessions).unwrap().count(), 0);
}

// The revision the installed Claude Code negotiates refuses a result that does not say it is
// complete, and loads no tool from it (measured with Claude Code 2.1.289).
#[tokio::test]
async fn a_client_on_the_2026_revision_is_told_each_result_is_complete_and_an_earlier_one_is_not() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "variables": { "PLOT": "told" } }))).await;
  let search = json!({ "name": "plant_search", "arguments": { "text": "told" } });

  for method in ["tools/list", "resources/list"] {
    let (_, listed) = rpc_on("2026-07-28", &host, Some(&token), "garden", method, json!({})).await;

    assert_eq!(listed["result"]["resultType"], "complete", "{method}: {listed}");
    assert_eq!(
      (&listed["result"]["ttlMs"], &listed["result"]["cacheScope"]),
      (&json!(0), &json!("private")),
      "{method}: {listed}"
    );
  }

  let (_, called) = rpc_on("2026-07-28", &host, Some(&token), "garden", "tools/call", search.clone()).await;

  assert_eq!(called["result"]["resultType"], "complete", "{called}");

  let (_, earlier) = rpc(&host, Some(&token), "garden", "tools/list", json!({})).await;

  assert!(earlier["result"].get("resultType").is_none(), "{earlier}");
}

#[tokio::test]
async fn records_and_the_issuer_token_survive_a_restart_and_the_same_tokens_work_after_it() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let (token, issuer) = {
    let host = scratch.start();

    (
      issue(&host, &record(&["garden.read"], json!({ "variables": { "PLOT": "kept" } }))).await,
      host.issuer.clone(),
    )
  };
  let host = scratch.start();
  let file = fs::read_dir(scratch.data.path().join("tool-host/sessions"))
    .unwrap()
    .next()
    .unwrap()
    .unwrap();

  assert_eq!(host.issuer, issuer);
  assert_eq!(
    text(&called(&host, &token, "garden", "plant_search", json!({ "text": "kept" })).await),
    "plot/kept  kept"
  );
  assert!(!file.file_name().to_string_lossy().contains(&token));
  assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
  assert_eq!(fs::metadata(scratch.issuer_file()).unwrap().permissions().mode() & 0o777, 0o600);
  assert_eq!(issued_ask(&host, Method::GET, "/health").await["ready"], true);
}

// A record's id, read off the file it is kept in: the one that appeared since `before`.
fn appeared(scratch: &Scratch, before: &[String]) -> String {
  fs::read_dir(scratch.data.path().join("tool-host/sessions"))
    .unwrap()
    .map(|entry| entry.unwrap().file_name().to_string_lossy().trim_end_matches(".json").to_owned())
    .find(|id| !before.contains(id))
    .unwrap()
}

// A session whose `expiresAt` has passed with nothing calling it: the beat drops its record, and what the record kept
// ends with it, while a session standing until revoked stands.
#[tokio::test]
async fn a_lapsed_session_is_dropped_on_the_next_beat_though_nothing_calls_it() {
  let scratch = Scratch::new();
  let host = scratch.start_with(&["--sweep-every-ms", "100"]);
  let sessions = scratch.data.path().join("tool-host/sessions");

  issue(&host, &record(&["web.read"], json!({}))).await;
  let standing_id = appeared(&scratch, &[]);
  issue(&host, &record(&["web.read"], json!({ "ttlMs": 1 }))).await;
  let lapsed_id = appeared(&scratch, std::slice::from_ref(&standing_id));
  let bound = std::time::Instant::now() + Duration::from_secs(30);

  while sessions.join(format!("{lapsed_id}.json")).exists() {
    assert!(std::time::Instant::now() < bound, "the lapsed session's record was never dropped");
    tokio::time::sleep(Duration::from_millis(20)).await;
  }

  assert!(sessions.join(format!("{standing_id}.json")).exists());
}

// "A call of an entry declaring a grant runs where the record's grants hold it" (docs/mcp-host.md, 「Grants」), on the
// tools face and on the control socket alike; an entry declaring none runs for any session holding it.
#[tokio::test]
async fn an_entry_declaring_a_grant_runs_only_where_the_records_grants_hold_it() {
  let scratch = Scratch::new();

  place_filer(&scratch);
  place_readings(&scratch);

  let host = scratch.start();
  let scribe = |grants: Value| record(&["notes.use"], json!({ "holderName": "scribe", "grants": grants }));
  let ungranted = issue(&host, &scribe(json!([]))).await;
  let elsewhere = issue(&host, &scribe(json!([{ "resource": "notes" }]))).await;
  let granted = issue(&host, &scribe(json!([{ "resource": "notes.file" }]))).await;
  let refused = called(&host, &ungranted, "notes", "note_add", json!({ "title": "x" })).await;

  assert_eq!(refused["result"]["isError"], true);
  assert!(text(&refused).contains("the session holds no grant for notes.file"), "{refused}");
  assert_eq!(
    called(&host, &elsewhere, "notes", "note_add", json!({ "title": "x" })).await["result"]["isError"],
    true
  );
  assert_eq!(
    text(&called(&host, &granted, "notes", "note_add", json!({ "title": "x" })).await),
    FILED
  );
  assert_eq!(text(&called(&host, &ungranted, "notes", "status", json!({})).await), CARRIED);

  let call = json!({ "namespace": "notes", "name": "note_add", "input": { "title": "x" } });
  let denied = control(&host, Method::POST, "/tool-calls", Some(&ungranted), Some(&call)).await;

  assert_eq!(denied.status, StatusCode::FORBIDDEN);
  assert_eq!(denied.json().unwrap()["code"], "forbidden");

  let made = control(&host, Method::POST, "/tool-calls", Some(&granted), Some(&call)).await;
  let made = made.json().unwrap();

  assert_eq!((&made["namespace"], &made["name"]), (&json!("notes"), &json!("note_add")));
  assert_eq!(made["result"]["content"][0]["text"], FILED);
  assert!(made["spentMs"].is_u64());
}

// A record holding bundles alone is shown and served their entries alone, each schema narrowed to what its entry
// shows and each call held to it; one holding the whole catalogue as well is shown each entry once and whole.
#[tokio::test]
async fn a_record_holding_a_bundle_alone_is_shown_its_tools_narrowed_and_one_holding_both_each_whole() {
  let scratch = Scratch::new();

  place_filer(&scratch);
  place_readings(&scratch);

  let host = scratch.start();
  let both = issue(
    &host,
    &record(&["notes.use", "notes.brief", "notes.send"], json!({ "holderName": "scribe" })),
  )
  .await;
  let bundles =
    issue(&host, &record(&["notes.brief", "notes.send"], json!({ "holderName": "scribe" }))).await;
  let whole = shown(&host, &both).await;
  let narrowed = shown(&host, &bundles).await;
  let names = |tools: &[(String, Value)]| tools.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();

  // The listing names the bundle that shows an entry, beside what holds it whole.
  let tools = control(&host, Method::GET, "/namespaces/notes/tools", Some(&both), None).await;
  let tools: Value = tools.json().unwrap();
  let filed = tools["items"]
    .as_array()
    .unwrap()
    .iter()
    .find(|tool| tool["name"] == "note_add")
    .unwrap();

  assert_eq!(filed["bundles"], json!(["notes.brief"]));

  assert_eq!(names(&whole).iter().filter(|name| *name == "note_add").count(), 1);
  assert!(names(&whole).contains(&"status".to_owned()));
  assert!(
    whole
      .iter()
      .any(|(name, schema)| name == "note_add" && schema["properties"]["scope"].is_object())
  );
  assert_eq!(names(&narrowed), ["note_add"]);

  let filing = &narrowed[0].1;
  let mut offered: Vec<&String> = filing["properties"].as_object().unwrap().keys().collect();

  offered.sort();
  assert_eq!(offered, ["text", "title"]);
  assert_eq!(filing["required"], json!(["title", "text"]));

  // A bundle's form is held to its own arguments, and acts under no grant.
  let refused =
    called(&host, &bundles, "notes", "note_add", json!({ "title": "x", "text": "y", "scope": 5 })).await;

  assert_eq!(refused["result"]["isError"], true);
  assert!(
    text(&refused).contains("was not called: its arguments do not fit its schema"),
    "{refused}"
  );
  assert_eq!(
    text(&called(&host, &bundles, "notes", "note_add", json!({ "title": "x", "text": "y" })).await),
    FILED
  );
  assert_eq!(called(&host, &bundles, "notes", "status", json!({})).await["error"]["code"], -32602);
}

// A record naming slots alone holds the entries that fill them, called by slot or by name, and nothing else.
#[tokio::test]
async fn a_session_of_slots_alone_calls_what_fills_them_and_nothing_else() {
  let scratch = Scratch::new();

  place_readers(&scratch);

  let host = scratch.start();
  let token = issue(
    &host,
    &json!({ "holderName": "tester", "slots": ["common/page"], "variables": { "PLOT": "slot" } }),
  )
  .await;
  let call = async |token: &str, body: Value| {
    control(&host, Method::POST, "/tool-calls", Some(token), Some(&body)).await
  };

  let filled = call(&token, json!({ "slot": "common/page", "input": {} })).await;

  assert_eq!(filled.status, StatusCode::OK);
  assert_eq!(filled.json().unwrap()["name"], "plant_get");

  let other = call(&token, json!({ "namespace": "garden", "name": "plant_search", "input": {} })).await;

  assert_eq!(other.status, StatusCode::NOT_FOUND);

  let unfilled = call(&token, json!({ "slot": "common/web-search", "input": {} })).await;

  assert_eq!(unfilled.status, StatusCode::NOT_FOUND);
  assert_eq!(unfilled.json().unwrap()["code"], "unfilled");

  let without = issue(&host, &json!({ "holderName": "tester", "slots": ["common/web-read"] })).await;
  let refused = call(&without, json!({ "slot": "common/page", "input": {} })).await;

  assert_eq!(refused.json().unwrap()["code"], "not-found");

  // An entry for the system alone runs for a record naming its slot, and for no other.
  let system = issue(&host, &json!({ "holderName": "tester", "slots": ["common/raster"] })).await;
  let run = call(&system, json!({ "slot": "common/raster", "input": {} })).await;

  assert_eq!(run.json().unwrap()["name"], "desk_page");

  let kept = call(&token, json!({ "slot": "common/raster", "input": {} })).await;

  assert_eq!(kept.json().unwrap()["code"], "not-found");

  let line = issued_ask(&host, Method::GET, "/lines/chat").await;

  assert_eq!(line["namespaces"], json!(["desk", "garden"]));
  assert_eq!(line["shown"], json!(["garden/plant_get"]));
  assert_eq!(line["held"]["web.pages"]["capabilities"], json!(["desk.read"]));
}
