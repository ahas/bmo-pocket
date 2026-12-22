//! The toolbook (docs/mcp-host.md): what it lists, describes and calls, with a session and with none.

use http::{HeaderValue, Method, StatusCode};
use serde_json::{Value, json};

use super::{
  CARRIED, ECHO_MANIFEST, ECHO_SCHEMA, ECHO_SCRIPT, FILED, NOTE_SCHEMA, PLANT_LIST_MANUAL, Scratch, called,
  control, issue, listed, place, place_filer, place_readers, place_readings, record, rpc, rpc_authorised,
  text, through,
};

// The toolbook (docs/toolbook.md): what a namespace does not list, listed, described and called through
// it by the dispatch a direct call takes.
#[tokio::test]
async fn the_toolbook_lists_describes_and_calls_what_the_namespaces_do_not_list() {
  let scratch = Scratch::new();

  place_readers(&scratch);
  place_filer(&scratch);
  place_readings(&scratch);

  let host = scratch.start();
  let seeker = issue(
    &host,
    &record(
      &["notes.use", "garden.read"],
      json!({ "holderName": "seeker", "variables": { "PLOT": "book" }, "grants": [{ "resource": "notes.file" }] }),
    ),
  )
  .await;

  // A seeker's record shows none of the `notes` namespace's entries, so every one it holds is booked.
  assert!(listed(&host, &seeker, "notes").await.is_empty());
  assert_eq!(listed(&host, &seeker, "toolbook").await, ["list", "describe", "call", "act"]);

  let listing = called(&host, &seeker, "toolbook", "list", json!({})).await;
  let book = text(&listing);

  for line in [
    "notes/history · call — The history, newest first.",
    "notes/status · call — The live work, as it stands.",
    "notes/note_add · act — Files a row.",
    "garden/plant_list · call — Asked with a bed, that bed's plants.",
  ] {
    assert!(book.lines().any(|listed| listed == line), "{line}\n{book}");
  }

  // Beside its lines, the list answers each tool as an object a program reads.
  let items = listing["result"]["structuredContent"]["items"].as_array().unwrap();

  assert_eq!(items.len(), book.lines().count());
  assert!(
    items.contains(&json!({ "tool": "notes/note_add", "reachedBy": "act", "summary": "Files a row." })),
    "{listing}"
  );

  let narrowed = called(&host, &seeker, "toolbook", "list", json!({ "query": "NEWEST" })).await;

  assert_eq!(text(&narrowed), "notes/history · call — The history, newest first.");
  assert_eq!(
    narrowed["result"]["structuredContent"],
    json!({
      "items": [{ "tool": "notes/history", "reachedBy": "call", "summary": "The history, newest first." }]
    })
  );

  // Each word of a query is looked for on its own, so words apart and one inside a possessive find the tool.
  let worded = called(&host, &seeker, "toolbook", "list", json!({ "query": "bed plants" })).await;

  assert_eq!(text(&worded), "garden/plant_list · call — Asked with a bed, that bed's plants.");

  let described =
    text(&called(&host, &seeker, "toolbook", "describe", json!({ "tool": "notes/history" })).await);

  assert!(
    described.starts_with(
      "notes/history — reached with call\nThe history, newest first.\nRead-only: yes\nInput schema: "
    ),
    "{described}"
  );
  assert!(described.contains("\nAnswers with: {"), "{described}");
  assert!(!described.contains("Manual:"), "{described}");

  // A tool whose manifest names a manual is described with its full text after the description.
  let planted =
    called(&host, &seeker, "toolbook", "describe", json!({ "tool": "garden/plant_list" })).await;
  let manual = text(&planted);

  assert!(
    manual.starts_with(
      "garden/plant_list — reached with call\nAsked with a bed, that bed's plants. Asked with none, the beds.\n\
       Manual:\n# plant_list\n\nPass `bed`, a bed's name, for that bed's plants.\nRead-only: yes\n"
    ),
    "{manual}"
  );

  // The description is also the tool in the control socket's shape, as the session's token reads it there.
  let shaped = &planted["result"]["structuredContent"];
  let reply = control(&host, Method::GET, "/namespaces/garden/tools/plant_list", Some(&seeker), None).await;

  assert_eq!(reply.status, StatusCode::OK, "{}", String::from_utf8_lossy(&reply.body));
  assert_eq!(*shaped, reply.json().unwrap());
  assert_eq!(shaped["reachedBy"], "call");
  assert_eq!(shaped["manual"], PLANT_LIST_MANUAL);
  let acting = called(&host, &seeker, "toolbook", "describe", json!({ "tool": "notes/note_add" })).await;

  assert_eq!(acting["result"]["structuredContent"]["reachedBy"], "act");

  // A booked tool answers through the toolbook and by its own name alike.
  assert_eq!(
    text(&through(&host, &seeker, "call", "notes/history", json!({ "limit": 3 })).await),
    CARRIED
  );
  assert_eq!(text(&called(&host, &seeker, "notes", "history", json!({ "limit": 3 })).await), CARRIED);
  assert!(text(&through(&host, &seeker, "call", "garden/plant_list", json!({})).await).contains("book"));

  // Arguments that do not fit are refused before anything runs, naming each and carrying the schema.
  let misfit = through(&host, &seeker, "call", "notes/history", json!({ "limit": "three" })).await;

  assert_eq!(misfit["result"]["isError"], true);
  assert!(
    text(&misfit)
      .starts_with("ERROR: notes/history was not called: its arguments do not fit its schema.\n- /limit: "),
    "{misfit}"
  );
  assert!(text(&misfit).contains("Its schema: {"), "{misfit}");

  // A tool that acts is reached with act alone.
  let refused = through(&host, &seeker, "call", "notes/note_add", json!({ "title": "x" })).await;

  assert_eq!(
    text(&refused),
    "ERROR: notes/note_add acts, so call does not reach it: call it with act."
  );
  assert_eq!(
    text(&through(&host, &seeker, "act", "notes/note_add", json!({ "title": "x" })).await),
    FILED
  );

  // A tool the session does not hold is refused by the words a direct call is.
  assert_eq!(
    text(&through(&host, &seeker, "call", "web/nope", json!({})).await),
    "ERROR: Tool web/nope not found"
  );
  assert_eq!(
    text(&called(&host, &seeker, "toolbook", "describe", json!({ "tool": "nope" })).await),
    "ERROR: Tool nope not found"
  );

  // A reader holds web.read alone: none of the `notes` namespace's entries is in a toolbook of its.
  let reader = issue(&host, &record(&["web.read"], json!({ "holderName": "reader" }))).await;

  assert_eq!(
    text(&called(&host, &reader, "toolbook", "list", json!({})).await),
    "No tool is reached through the toolbook in this session."
  );
  assert_eq!(
    text(&through(&host, &reader, "call", "notes/history", json!({})).await),
    "ERROR: Tool notes/history not found"
  );
}

// "A tool's manual is read with no session" (docs/toolbook.md, 「Read with no session」): a toolbook request
// carrying no token lists and describes the whole shared catalogue, marked so, and is refused every call, naming the
// next step; a token naming no session is still turned away.
#[tokio::test]
async fn with_no_session_the_toolbook_lists_and_describes_the_whole_catalogue_and_calls_nothing() {
  let scratch = Scratch::new();

  place_readers(&scratch);
  place_filer(&scratch);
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

  let host = scratch.start();
  let unnamed = |tool: &'static str, arguments: Value| {
    rpc(&host, None, "toolbook", "tools/call", json!({ "name": tool, "arguments": arguments }))
  };
  let read_with_no_session = mcp_host::toolbook::SESSIONLESS;

  // The toolbook's own four tools, as a session is shown them.
  let (status, shown) = rpc(&host, None, "toolbook", "tools/list", json!({})).await;

  assert_eq!(status, StatusCode::OK, "{shown}");
  assert_eq!(shown["result"]["tools"].as_array().unwrap().len(), 4, "{shown}");

  // Every entry of every namespace, whichever capability it names, and none for the system alone.
  let (status, listing) = unnamed("list", json!({})).await;
  let book = text(&listing);
  let items = &listing["result"]["structuredContent"]["items"];
  let tools: Vec<&str> =
    items.as_array().unwrap().iter().map(|item| item["tool"].as_str().unwrap()).collect();

  assert_eq!(status, StatusCode::OK, "{listing}");
  assert!(book.starts_with(&format!("{read_with_no_session}\n")), "{book}");
  assert_eq!(listing["result"]["structuredContent"]["sessionless"], true);

  for tool in [
    "desk/desk_owed",
    "garden/plant_list",
    "garden/echo_hidden",
    "notes/note_add",
    "notes/echo_note",
  ] {
    assert!(tools.contains(&tool), "{tool}: {tools:?}");
  }

  assert!(!tools.contains(&"garden/echo_quiet"), "{tools:?}");

  // A manual read whole, the tool in its one shape.
  let (_, planted) = unnamed("describe", json!({ "tool": "garden/plant_list" })).await;
  let shaped = &planted["result"]["structuredContent"];

  assert!(
    text(&planted).starts_with(&format!("{read_with_no_session}\ngarden/plant_list — ")),
    "{planted}"
  );
  assert_eq!(shaped["manual"], PLANT_LIST_MANUAL);
  assert_eq!(shaped["reachedBy"], "call");
  assert_eq!(shaped["sessionless"], true);
  assert_eq!(
    text(&unnamed("describe", json!({ "tool": "garden/echo_quiet" })).await.1),
    "ERROR: Tool garden/echo_quiet not found"
  );

  // Neither proxy calls anything, and each says where a call is made from.
  for proxy in ["call", "act"] {
    let (_, refused) = unnamed(proxy, json!({ "tool": "garden/plant_get", "arguments": {} })).await;
    let said = text(&refused);

    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(said.contains("a tool is called from an agent's session"), "{said}");
    assert!(
      said.contains("Read it here with describe, then call it from an agent's session."),
      "{said}"
    );
  }

  // Only a request with no Authorization header is one with no session: any header naming no session is turned
  // away, a token naming none, another scheme, a blank bearer and bytes that do not read alike.
  for authorization in [
    &b"Bearer nope"[..],
    b"Basic dXNlcjpwYXNz",
    b"Bearer ",
    b"Bearer    ",
    b"garbage",
    b"Bearer \xff\xfe",
  ] {
    let header = HeaderValue::from_bytes(authorization).unwrap();
    let (status, answer) = rpc_authorised(
      "2025-06-18",
      &host,
      Some(header),
      "toolbook",
      "tools/call",
      json!({ "name": "list", "arguments": {} }),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED, "{}: {answer}", String::from_utf8_lossy(authorization));
    assert_eq!(answer["code"], "unauthorized");
  }
}
