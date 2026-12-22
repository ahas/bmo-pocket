//! Tools placed into the running host's tree (docs/mcp-host.md, 「Placed tools」).

use std::fs;
use std::path::Path;

use bmo_pocket_client::transport::request;
use bmo_pocket_client::{EventKind, EventQuery, Pocket};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{
  CARRIED, ECHO_MANIFEST, ECHO_SCHEMA, ECHO_SCRIPT, NOTE_SCHEMA, Scratch, alive, book, called, control,
  handed, issue, issued_ask, place, place_filer, place_readings, record, rpc, text, through, until,
};

// A tool serving a namespace's resources and no entry, whose executable keeps what each request handed it under
// the scratch's calls, lists one procedure, reads it, and refuses a read of any other with why.
const PAPERS_MANIFEST: &str = r#"
[tool]
name = "papers"
protocol = 1
language = "python"
run = ["python3", "papers.py"]
timeout = 20

[resources]
namespace = "papers"
capabilities = ["papers.read"]
"#;

const PAPERS_SCRIPT: &str = r#"
import json, sys, time

asked = json.load(sys.stdin)
open(f"{CALLS}/{time.time_ns()}.in", "w").write(json.dumps(asked))

if asked["kind"] == "resources_list":
    print(json.dumps({"resources": [{"uri": "papers://procedure/carried", "name": "carried", "mimeType": "text/markdown"}]}))
elif asked["uri"] == "papers://procedure/carried":
    print(json.dumps({"contents": [{"uri": asked["uri"], "mimeType": "text/markdown", "text": "carried"}]}))
else:
    print(json.dumps({"error": "no procedure named " + asked["uri"]}))
"#;

fn place_papers(scratch: &Scratch) {
  let script = format!("CALLS = {:?}\n{PAPERS_SCRIPT}", scratch.calls().display().to_string());

  place(&scratch.tools(), "papers", &[("tool.toml", PAPERS_MANIFEST), ("papers.py", &script)]);
}

// A placed tool is started with nothing of the call on its command line and is handed the call on standard
// input, and a namespace serving resources alone holds no tool the control socket answers.
#[tokio::test]
async fn resources_are_listed_and_read_by_their_placed_tool_handed_the_record_and_the_request_on_standard_input()
 {
  let scratch = Scratch::new();

  place_papers(&scratch);

  let host = scratch.start();
  let reader = issue(&host, &record(&["papers.read"], json!({ "holderName": "seeker" }))).await;
  let stranger = issue(&host, &record(&["garden.read"], json!({}))).await;
  let (_, resources) = rpc(&host, Some(&reader), "papers", "resources/list", json!({})).await;

  assert_eq!(resources["result"]["resources"][0]["uri"], "papers://procedure/carried");

  let (_, read) = rpc(
    &host,
    Some(&reader),
    "papers",
    "resources/read",
    json!({ "uri": "papers://procedure/carried" }),
  )
  .await;

  assert_eq!(read["result"]["contents"][0]["text"], CARRIED);

  let (_, refused) = rpc(
    &host,
    Some(&reader),
    "papers",
    "resources/read",
    json!({ "uri": "papers://procedure/missing" }),
  )
  .await;

  assert_eq!(refused["error"]["message"], "no procedure named papers://procedure/missing");

  let calls = handed(&scratch);

  assert_eq!(calls.len(), 3);
  assert_eq!(calls[0]["kind"], "resources_list");
  assert_eq!(calls[0]["session"]["holderName"], "seeker");
  assert!(!calls[0].to_string().contains(&reader));
  assert_eq!(
    (&calls[1]["kind"], &calls[1]["uri"]),
    (&json!("resources_read"), &json!("papers://procedure/carried"))
  );
  assert!(
    rpc(&host, Some(&stranger), "papers", "resources/list", json!({})).await.1["result"]["resources"]
      .as_array()
      .unwrap()
      .is_empty()
  );
  assert_eq!(handed(&scratch).len(), 3);
  assert_eq!(
    control(&host, Method::GET, "/namespaces/papers", Some(&host.issuer), None).await.status,
    StatusCode::NOT_FOUND
  );
}

// A placed sending entry, declaring the verb it needs and its icon beside it.
const STAMPER_MANIFEST: &str = r#"
[tool]
name = "stamper"
protocol = 1
language = "python"
run = ["python3", "stamper.py"]
timeout = 20

[[entry]]
namespace = "notes"
name = "stamp"
description = "Sends a stamp."
input = "any.json"
capabilities = ["notes.use"]
hints = { open_world = true }

[entry.facts]
verb = "stamp"
icon = "i-lucide-stamp"
"#;

// A namespace says which record a call leaves, by what the call was.
#[tokio::test]
async fn a_namespace_says_its_digest_its_sending_verbs_its_records_and_its_icons() {
  let scratch = Scratch::new();

  place(
    &scratch.tools(),
    "stamper",
    &[
      ("tool.toml", STAMPER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("stamper.py", ""),
    ],
  );
  place_filer(&scratch);

  let host = scratch.start();
  let notes = issued_ask(&host, Method::GET, "/namespaces/notes").await;
  let facts = &notes["facts"];
  let named = |field: &str, value: &str| -> Vec<(String, String)> {
    facts[field]
      .as_array()
      .unwrap()
      .iter()
      .map(|one| (one["name"].as_str().unwrap().to_owned(), one[value].as_str().unwrap().to_owned()))
      .collect()
  };

  assert_eq!((notes["name"].as_str(), notes["toolCount"].as_u64()), (Some("notes"), Some(2)));
  assert_eq!(facts["digest"].as_str().unwrap().len(), 64);
  assert_eq!(named("sending", "verb"), [("stamp".to_owned(), "stamp".to_owned())]);
  assert_eq!(named("records", "record"), [("note_add".to_owned(), "note-add".to_owned())]);
  assert!(named("icons", "icon").contains(&("stamp".to_owned(), "i-lucide-stamp".to_owned())));
  assert_eq!(
    control(&host, Method::GET, "/namespaces/garden", Some(&host.issuer), None).await.status,
    StatusCode::NOT_FOUND
  );
}

// A placed tool taken away, as the deployment takes one out.
fn take_away(tools: &Path, folder: &str) {
  let gone = tools.join(folder).join(".taken");

  fs::rename(tools.join(folder).join(".placed"), &gone).unwrap();
  fs::remove_dir_all(tools.join(folder)).unwrap();
}

// "Placed tools" (docs/mcp-host.md, 「Placed tools」): a tool folder placed into a running host's tree is listed,
// described and called through `call` or `act` under the capability and grant checks, then taken away and gone,
// the host's process the same one throughout.
#[tokio::test]
async fn a_tool_folder_placed_into_a_running_hosts_tree_is_served_through_the_toolbook_and_gone_once_taken_away()
 {
  let scratch = Scratch::new();

  place_readings(&scratch);

  let mut host = scratch.start();
  let pid = host.child.id();
  let seeker = |grants: Value| {
    record(&["garden.read", "notes.use"], json!({ "holderName": "seeker", "grants": grants }))
  };
  let token = issue(&host, &seeker(json!([]))).await;
  let keeper = issue(&host, &seeker(json!([{ "resource": "notes.echo" }]))).await;

  assert!(!book(&host, &token).await.contains("echo_back"));
  assert_eq!(
    rpc(&host, Some(&token), "echoes", "tools/list", json!({})).await.0,
    StatusCode::NOT_FOUND
  );

  let standing = issued_ask(&host, Method::GET, "/namespaces/notes").await;

  place(
    &scratch.tools(),
    "echo",
    &[
      ("tool.toml", ECHO_MANIFEST),
      ("echo.json", ECHO_SCHEMA),
      ("note.json", NOTE_SCHEMA),
      ("echo.py", ECHO_SCRIPT),
    ],
  );
  let (at, held) = (&host, token.as_str());

  until(
    "the placed tool",
    move || async move { book(at, held).await.contains("garden/echo_back") },
  )
  .await;

  let issuer = Pocket::at(&host.control, host.issuer.clone());

  until("the placement told", || {
    let issuer = &issuer;

    async move {
      let page = issuer.events(&EventQuery::default()).await.unwrap();

      page
        .items
        .iter()
        .any(|event| event.kind == EventKind::ToolPlaced && event.data.tool == "echo")
    }
  })
  .await;

  let listed = book(&host, &token).await;
  // Calls open and read the tool's files, which is no change to what is placed.
  let readings = || scratch.log().matches("mcp-host: read ").count();
  let read_before_calls = readings();

  assert!(
    listed.lines().any(|line| line == "garden/echo_back · call — Says the text back."),
    "{listed}"
  );
  assert!(listed.lines().any(|line| line == "notes/echo_note · act — Notes the text."), "{listed}");
  assert!(!listed.contains("echo_hidden") && !listed.contains("echo_quiet"), "{listed}");
  assert!(
    text(&called(&host, &token, "toolbook", "describe", json!({ "tool": "garden/echo_back" })).await)
      .starts_with("garden/echo_back — reached with call\nSays the text back. Then more.\nRead-only: yes\nInput schema: {")
  );
  assert_eq!(rpc(&host, Some(&token), "echoes", "tools/list", json!({})).await.0, StatusCode::OK);

  // Called through the toolbook and by its own name alike, its arguments held to the schema in its folder.
  assert_eq!(
    text(&through(&host, &token, "call", "garden/echo_back", json!({ "text": "hi" })).await),
    "seeker:hi"
  );
  assert_eq!(
    text(&called(&host, &token, "garden", "echo_back", json!({ "text": "x" })).await),
    "seeker:x"
  );
  assert!(
    text(&through(&host, &token, "call", "garden/echo_back", json!({ "text": 3 })).await)
      .contains("was not called: its arguments do not fit its schema")
  );

  // An entry that acts is reached with act alone, and runs only for a session holding its grant.
  assert!(
    text(&through(&host, &token, "call", "notes/echo_note", json!({ "text": "n" })).await)
      .contains("call it with act")
  );
  assert!(
    text(&through(&host, &token, "act", "notes/echo_note", json!({ "text": "n" })).await)
      .contains("the session holds no grant for notes.echo")
  );
  assert_eq!(
    text(&through(&host, &keeper, "act", "notes/echo_note", json!({ "text": "n" })).await),
    "seeker:n"
  );

  // Its call-back socket reaches what the session could, and the entries for the system alone.
  let via = |to: &str, with: Value| json!({ "text": "a", "via": to, "with": with });

  assert_eq!(
    text(
      &through(
        &host,
        &token,
        "call",
        "garden/echo_back",
        via("garden/echo_hidden", json!({ "text": "h" }))
      )
      .await
    ),
    "seeker:a via ERROR: Tool garden/echo_hidden not found"
  );
  assert_eq!(
    text(
      &through(
        &host,
        &token,
        "call",
        "garden/echo_back",
        via("garden/echo_quiet", json!({ "text": "q" }))
      )
      .await
    ),
    "seeker:a via seeker:q"
  );
  assert!(
    text(
      &through(
        &host,
        &token,
        "call",
        "garden/echo_back",
        via("notes/echo_note", json!({ "text": "b" }))
      )
      .await
    )
    .contains("the session holds no grant for notes.echo")
  );
  assert_eq!(
    text(
      &through(
        &host,
        &token,
        "call",
        "garden/echo_back",
        json!({ "text": "c", "claim": "https://www.example.org/p" })
      )
      .await
    ),
    r#"seeker:c claimed {"arguments": {"page": "https://www.example.org/p"}, "entry": "web/echo_page"}"#
  );

  // A call that ends badly fails saying so.
  assert_eq!(
    text(&through(&host, &token, "call", "garden/echo_broken", json!({ "text": "b" })).await),
    "ERROR: garden/echo_broken failed: it ended with code 3: it broke"
  );
  assert_eq!(readings(), read_before_calls, "{}", scratch.log());

  // Its namespace's tools and facts carry what its manifest says.
  let page = issued_ask(&host, Method::GET, "/namespaces/web/tools/echo_page").await;

  assert_eq!(page["listing"]["line"], "echo_page: a page of example.org");

  let notes = issued_ask(&host, Method::GET, "/namespaces/notes").await;

  assert!(
    notes["facts"]["icons"]
      .as_array()
      .unwrap()
      .contains(&json!({ "name": "echo_note", "icon": "i-lucide-notebook" }))
  );
  // The digest is reckoned over every entry of the namespace the token sees, so an entry placed beside those
  // standing moves it, and a namespace none of whose entries says anything still has its digest once it holds an entry.
  assert_ne!(notes["facts"]["digest"], standing["facts"]["digest"]);
  assert_eq!(
    issued_ask(&host, Method::GET, "/namespaces/garden").await["facts"]["digest"]
      .as_str()
      .unwrap()
      .len(),
    64
  );

  // An item a placed entry adds to a list of its namespace's facts stands headed with its name.
  let web = issued_ask(&host, Method::GET, "/namespaces/web").await;

  assert_eq!(
    web["facts"]["sites"].as_array().unwrap().last().unwrap(),
    &json!({ "name": "echo_page", "site": "example.org", "reads": ["example.org"] })
  );

  let tools = issued_ask(&host, Method::GET, "/namespaces/garden/tools").await;

  assert!(
    tools["items"]
      .as_array()
      .unwrap()
      .iter()
      .any(|tool| tool["name"] == "echo_quiet" && tool["system"] == true)
  );

  // An entry for the system alone of the record's namespaces is called through the control socket.
  let quiet = json!({ "namespace": "garden", "name": "echo_quiet", "input": { "text": "s" } });
  let system = control(&host, Method::POST, "/tool-calls", Some(&token), Some(&quiet))
    .await
    .json()
    .unwrap();

  assert_eq!(system["result"]["content"][0]["text"], "seeker:s");

  // A call whose caller hangs up before it answers has every process it started ended.
  let held = scratch.data.path().join("held.pid");
  let asked = json!({ "namespace": "garden", "name": "echo_quiet", "input": { "text": "h", "hold": held.to_string_lossy() } });
  let (socket, bearer) = (host.control.clone(), token.clone());
  let hanging = tokio::spawn(async move {
    request(&socket, Method::POST, "/tool-calls", Some(&bearer), Some(&asked)).await
  });

  until("the held process", || {
    let held = held.clone();

    async move { fs::read_to_string(&held).is_ok_and(|pid| !pid.trim().is_empty()) }
  })
  .await;

  let started = fs::read_to_string(&held).unwrap();

  assert!(alive(&started));

  hanging.abort();
  until("the held process's end", || {
    let started = started.clone();

    async move { !alive(&started) }
  })
  .await;

  // The control socket names the entry that claims an address, asked as the call-back socket asks, and none for
  // one no entry claims.
  let claimed = |address: &str| {
    let asked = json!({ "resource": address });
    let (host, token) = (&host, token.clone());

    async move { control(host, Method::POST, "/claims", Some(&token), Some(&asked)).await.json().unwrap() }
  };

  assert_eq!(
    claimed("https://www.example.org/p").await,
    json!({
      "resource": "https://www.example.org/p", "granted": true, "reason": null, "namespace": "web",
      "toolName": "echo_page", "arguments": { "page": "https://www.example.org/p" },
    })
  );
  assert_eq!(
    claimed("https://example.com/p").await,
    json!({
      "resource": "https://example.com/p", "granted": false, "reason": "no tool the session holds claims it",
      "namespace": null, "toolName": null, "arguments": null,
    })
  );

  // A folder that does not read is said in the log and leaves the rest served.
  place(&scratch.tools(), "broken", &[("tool.toml", "[tool]\nname = \"broken\"\n")]);
  let watched = &scratch;

  until("the refusal in the log", move || async move {
    watched.log().contains("left out tools/broken: ")
  })
  .await;
  assert_eq!(
    text(&through(&host, &token, "call", "garden/echo_back", json!({ "text": "on" })).await),
    "seeker:on"
  );

  take_away(&scratch.tools(), "echo");
  let (at, held) = (&host, token.as_str());

  until("the tool gone", move || async move { !book(at, held).await.contains("echo_back") }).await;

  assert_eq!(
    text(&through(&host, &token, "call", "garden/echo_back", json!({ "text": "x" })).await),
    "ERROR: Tool garden/echo_back not found"
  );
  assert_eq!(
    rpc(&host, Some(&token), "echoes", "tools/list", json!({})).await.0,
    StatusCode::NOT_FOUND
  );
  assert!(host.child.try_wait().unwrap().is_none());
  assert_eq!(host.child.id(), pid);
}
