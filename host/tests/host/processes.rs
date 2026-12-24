//! The processes the host keeps and ends: shared helpers, a stop, a caller that goes, the control socket.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use bmo_pocket_client::transport::{Reply, request};
use http::{Method, Request, StatusCode};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

use super::calls::WAITER_MANIFEST;
use super::{
  HOLDER_SCRIPT, Running, Scratch, alive, book, control, end_of, issue, issued_ask, on_tools_face, place,
  quiet, record, text, through, until,
};

const COUNTER_MANIFEST: &str = "[tool]\nname = \"counter\"\nprotocol = 1\nrun = [\"python3\", \"counter.py\"]\ntimeout = 10\n\n[helper]\ndescription = \"A count one record's calls share.\"\n";

const COUNTER_SCRIPT: &str = r#"
import json, os, socket, sys

handed = json.load(sys.stdin)
record = handed["session"]
open(os.path.join(os.environ["PIDS"], "helper-" + record["holderName"] + ".pid"), "w").write(str(os.getpid()))
listener = socket.socket(socket.AF_UNIX)
listener.bind(handed["socket"])
listener.listen()
print("listening", flush=True)
count = 0

while True:
    asked, _ = listener.accept()
    count += 1
    asked.sendall(f"{count}\n".encode())
    asked.close()
"#;

const TALLY_MANIFEST: &str = "[tool]\nname = \"tally\"\nprotocol = 1\nrun = [\"python3\", \"tally.py\"]\ntimeout = 10\nshared = [\"counter\"]\n\n[[entry]]\nnamespace = \"garden\"\nname = \"tally\"\ndescription = \"Counts this record's calls.\"\ninput = \"any.json\"\ncapabilities = [\"garden.read\"]\nhints = { read_only = true }\n";

const TALLY_SCRIPT: &str = r#"
import json, socket, sys

handed = json.load(sys.stdin)

with socket.socket(socket.AF_UNIX) as line:
    line.connect(handed["shared"]["counter"])
    count = line.makefile().readline().strip()

print(json.dumps({"content": [{"type": "text", "text": count}]}))
"#;

const CHATTY_MANIFEST: &str = "[tool]\nname = \"chatty\"\nprotocol = 1\nrun = [\"python3\", \"chatty.py\"]\nmode = \"server\"\ntimeout = 10\n\n[[entry]]\nnamespace = \"garden\"\nname = \"chatty\"\ndescription = \"Says which server answered.\"\ninput = \"any.json\"\ncapabilities = [\"garden.read\"]\nhints = { read_only = true }\n";

// A server speaking MCP over its standard input and output, as little of it as a call needs.
const CHATTY_SCRIPT: &str = r#"
import json, os, sys

start = json.loads(os.environ["BMO_TOOL_START"])
calls = 0

for line in sys.stdin:
    message = json.loads(line)

    if "id" not in message or "method" not in message:
        continue

    if message["method"] == "initialize":
        result = {"protocolVersion": message["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "chatty", "version": "1"}}
    elif message["method"] == "tools/call":
        calls += 1
        result = {"content": [{"type": "text", "text": f"{start['session']['holderName']}:{os.getpid()}:{calls}"}]}
    else:
        result = {}

    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
"#;

#[tokio::test]
async fn a_shared_helper_serves_one_records_calls_and_ends_with_it_and_a_server_tool_keeps_one_process_per_record()
 {
  let scratch = Scratch::new();
  let host = scratch.start();
  let any = r#"{ "type": "object" }"#;
  let pids = scratch.data.path().to_string_lossy().into_owned();
  let one = issue(
    &host,
    &record(&["garden.read"], json!({ "holderName": "one", "variables": { "PIDS": pids } })),
  )
  .await;
  let two = issue(
    &host,
    &record(&["garden.read"], json!({ "holderName": "two", "variables": { "PIDS": pids } })),
  )
  .await;

  // A shared helper is registered like any tool, through the registry's command.
  let helper = scratch.data.path().join("counter-source");

  fs::create_dir_all(&helper).unwrap();
  fs::write(helper.join("tool.toml"), COUNTER_MANIFEST).unwrap();
  fs::write(helper.join("counter.py"), COUNTER_SCRIPT).unwrap();

  let registered = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
    .arg("--data-root")
    .arg(scratch.data.path())
    .arg("put")
    .arg(&helper)
    .output()
    .unwrap();

  assert!(registered.status.success(), "{}", String::from_utf8_lossy(&registered.stderr));
  place(
    &scratch.tools(),
    "tally",
    &[("tool.toml", TALLY_MANIFEST), ("any.json", any), ("tally.py", TALLY_SCRIPT)],
  );
  place(
    &scratch.tools(),
    "chatty",
    &[("tool.toml", CHATTY_MANIFEST), ("any.json", any), ("chatty.py", CHATTY_SCRIPT)],
  );
  let (at, held) = (&host, one.as_str());

  until(
    "the placed tools",
    move || async move { book(at, held).await.contains("garden/chatty") },
  )
  .await;

  assert_eq!(text(&through(&host, &one, "call", "garden/tally", json!({})).await), "1");
  assert_eq!(text(&through(&host, &one, "call", "garden/tally", json!({})).await), "2");
  assert_eq!(text(&through(&host, &two, "call", "garden/tally", json!({})).await), "1");

  let first = text(&through(&host, &one, "call", "garden/chatty", json!({})).await);
  let (served, count) = first.rsplit_once(':').unwrap();

  assert!(served.starts_with("one:") && count == "1", "{first}");
  assert_eq!(
    text(&through(&host, &one, "call", "garden/chatty", json!({})).await),
    format!("{served}:2")
  );
  assert!(text(&through(&host, &two, "call", "garden/chatty", json!({})).await).starts_with("two:"));

  // Revoked, the record's helper ends; the other record's goes on.
  let helper_one = fs::read_to_string(scratch.data.path().join("helper-one.pid")).unwrap();
  let helper_two = fs::read_to_string(scratch.data.path().join("helper-two.pid")).unwrap();
  let revoked =
    control(&host, Method::DELETE, &format!("/tool-sessions/{one}"), Some(&host.issuer), None).await;

  assert_eq!(revoked.status, StatusCode::NO_CONTENT);
  let ended = helper_one.as_str();

  until("the helper's end", move || async move { !alive(ended) }).await;
  assert!(alive(&helper_two));
  assert_eq!(text(&through(&host, &two, "call", "garden/tally", json!({})).await), "2");
}

const EDITION_MANIFEST: &str = "[tool]\nname = \"edition\"\nprotocol = 1\nrun = [\"python3\", \"edition.py\"]\n\n[helper]\ndescription = \"Says which version of itself answers.\"\n";

// A helper noting its starts, process and folder by version, answering each asking with the version read off that
// folder; a version marked broken ends before it listens.
const EDITION_SCRIPT: &str = r#"
import json, os, socket, sys

handed = json.load(sys.stdin)
version = lambda: open("version.txt").read()
pids = handed["session"]["variables"]["PIDS"]
if os.path.exists(os.path.join(pids, "broken-" + version())):
    sys.exit(1)
noted = os.path.join(pids, "edition-" + version())
open(noted + ".starts", "a").write("x")
open(noted + ".pid", "w").write(str(os.getpid()))
open(noted + ".dir", "w").write(os.getcwd())
listener = socket.socket(socket.AF_UNIX)
listener.bind(handed["socket"])
listener.listen()
print("listening", flush=True)

while True:
    asked, _ = listener.accept()
    asked.sendall(f"{version()}\n".encode())
    asked.close()
"#;

const ASKER_MANIFEST: &str = "[tool]\nname = \"asker\"\nprotocol = 1\nrun = [\"python3\", \"asker.py\"]\ntimeout = 10\nshared = [\"edition\"]\n\n[[entry]]\nnamespace = \"garden\"\nname = \"ask\"\ndescription = \"Asks the helper its version.\"\ninput = \"any.json\"\ncapabilities = [\"garden.read\"]\nhints = { read_only = true }\n";

// Handed two files, it says it runs through the first and asks the helper only once the second stands.
const ASKER_SCRIPT: &str = r#"
import json, os, socket, sys, time

handed = json.load(sys.stdin)
arguments = handed["arguments"]

if "started" in arguments:
    open(arguments["started"], "w").close()
    while not os.path.exists(arguments["released"]):
        time.sleep(0.01)

with socket.socket(socket.AF_UNIX) as line:
    line.connect(handed["shared"]["edition"])
    version = line.makefile().readline().strip()

print(json.dumps({"content": [{"type": "text", "text": version}]}))
"#;

const TELLER_MANIFEST: &str = "[tool]\nname = \"teller\"\nprotocol = 1\nrun = [\"python3\", \"teller.py\"]\nmode = \"server\"\ntimeout = 10\nshared = [\"edition\"]\n\n[[entry]]\nnamespace = \"garden\"\nname = \"tell\"\ndescription = \"Asks the helper its version from a server.\"\ninput = \"any.json\"\ncapabilities = [\"garden.read\"]\nhints = { read_only = true }\n";

// A server asking the helper at the socket it was started with.
const TELLER_SCRIPT: &str = r#"
import json, os, socket, sys

start = json.loads(os.environ["BMO_TOOL_START"])

for line in sys.stdin:
    message = json.loads(line)

    if "id" not in message or "method" not in message:
        continue

    if message["method"] == "initialize":
        result = {"protocolVersion": message["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "teller", "version": "1"}}
    elif message["method"] == "tools/call":
        with socket.socket(socket.AF_UNIX) as asking:
            asking.connect(start["shared"]["edition"])
            result = {"content": [{"type": "text", "text": asking.makefile().readline().strip()}]}
    else:
        result = {}

    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
"#;

// The helper registered anew as this version, through the registry's command.
fn put_edition(root: &Path, version: &str) {
  let source = root.join("edition-source");

  fs::create_dir_all(&source).unwrap();
  fs::write(source.join("tool.toml"), EDITION_MANIFEST).unwrap();
  fs::write(source.join("edition.py"), EDITION_SCRIPT).unwrap();
  fs::write(source.join("version.txt"), version).unwrap();

  let registered = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
    .arg("--data-root")
    .arg(root)
    .arg("put")
    .arg(&source)
    .output()
    .unwrap();

  assert!(registered.status.success(), "{}", String::from_utf8_lossy(&registered.stderr));
}

// A host with the helper at its first version and the two tools sharing it placed, and a session's token.
async fn editions(scratch: &Scratch) -> (Running, String) {
  let root = scratch.data.path();
  let any = r#"{ "type": "object" }"#;
  let host = scratch.start();

  put_edition(root, "v1");
  place(
    &scratch.tools(),
    "asker",
    &[("tool.toml", ASKER_MANIFEST), ("any.json", any), ("asker.py", ASKER_SCRIPT)],
  );
  place(
    &scratch.tools(),
    "teller",
    &[("tool.toml", TELLER_MANIFEST), ("any.json", any), ("teller.py", TELLER_SCRIPT)],
  );

  let token = issue(
    &host,
    &record(&["garden.read"], json!({ "variables": { "PIDS": root.to_string_lossy() } })),
  )
  .await;
  let (at, held) = (&host, token.as_str());

  until("the placed tools", move || async move { book(at, held).await.contains("garden/tell") }).await;
  (host, token)
}

// "A helper placed anew answers from the next call" (docs/mcp-host.md, 「Shared helpers」), in a session already
// open: the call in flight keeps the old process and its folder, and both go once it has answered.
#[tokio::test]
async fn a_helper_placed_anew_answers_a_running_sessions_next_call_and_the_old_one_ends_after_its_last() {
  let scratch = Scratch::new();
  let root = scratch.data.path().to_path_buf();
  let any = r#"{ "type": "object" }"#;
  let (host, token) = editions(&scratch).await;
  let (at, held) = (&host, token.as_str());
  let ask =
    move |entry: &'static str| async move { text(&through(at, held, "call", entry, json!({})).await) };
  let noted = |file: &str| fs::read_to_string(root.join(file)).unwrap();

  assert_eq!(ask("garden/ask").await, "v1");
  assert_eq!(ask("garden/tell").await, "v1");

  let (old, old_dir) = (noted("edition-v1.pid"), noted("edition-v1.dir"));

  // Another tool placed has the catalogue read again, the helper's version the same.
  place(&scratch.tools(), "tally", &[("tool.toml", TALLY_MANIFEST), ("any.json", any)]);
  until(
    "the reading again",
    move || async move { book(at, held).await.contains("garden/tally") },
  )
  .await;
  assert_eq!(ask("garden/ask").await, "v1");
  assert_eq!(noted("edition-v1.pid"), old);

  let (started, released) = (root.join("ask.started"), root.join("ask.released"));
  let holding = json!({ "started": started, "released": released });
  let (in_flight, ()) = tokio::join!(through(at, held, "call", "garden/ask", holding), async {
    until("the held call's start", || async { started.exists() }).await;
    put_edition(&root, "v2");
    until("the newer helper's answer", move || async move { ask("garden/ask").await == "v2" }).await;
    assert_eq!(ask("garden/tell").await, "v2");
    assert!(alive(&old), "the helper a call still holds was ended");
    assert!(fs::exists(&old_dir).unwrap(), "the folder of a helper still running was taken away");
    fs::write(&released, "").unwrap();
  });

  assert_eq!(text(&in_flight), "v1");
  until("the old helper and its folder to go", || async {
    !alive(&old) && !fs::exists(&old_dir).unwrap()
  })
  .await;
}

// A newer version that does not start takes no place: its calls fail, the old one serves the call that holds it,
// and a later call starts the newer one, once for calls that come together.
#[tokio::test]
async fn a_newer_helper_that_does_not_start_leaves_the_old_one_in_place_and_the_next_call_tries_again() {
  let scratch = Scratch::new();
  let root = scratch.data.path().to_path_buf();
  let (host, token) = editions(&scratch).await;
  let (at, held) = (&host, token.as_str());
  let ask =
    move |entry: &'static str| async move { text(&through(at, held, "call", entry, json!({})).await) };
  let noted = |file: &str| fs::read_to_string(root.join(file)).unwrap();
  let refused = "the shared helper `edition`: it ended before it listened";

  assert_eq!(ask("garden/ask").await, "v1");

  let (old, old_dir) = (noted("edition-v1.pid"), noted("edition-v1.dir"));
  let (started, released) = (root.join("ask.started"), root.join("ask.released"));
  let holding = json!({ "started": started, "released": released });
  let (in_flight, ()) = tokio::join!(through(at, held, "call", "garden/ask", holding), async {
    until("the held call's start", || async { started.exists() }).await;
    fs::write(root.join("broken-v2"), "").unwrap();
    put_edition(&root, "v2");
    until("the newer helper's failure", move || async move {
      ask("garden/ask").await.contains(refused)
    })
    .await;

    for entry in ["garden/ask", "garden/tell"] {
      let answered = ask(entry).await;

      assert!(answered.contains(refused), "{answered}");
    }

    assert!(alive(&old), "the helper was ended though no newer one listens");
    assert!(fs::exists(&old_dir).unwrap());
    fs::write(&released, "").unwrap();
  });

  assert_eq!(text(&in_flight), "v1");
  assert!(alive(&old));

  fs::remove_file(root.join("broken-v2")).unwrap();

  let (one, other) = tokio::join!(ask("garden/ask"), ask("garden/ask"));

  assert_eq!((one.as_str(), other.as_str()), ("v2", "v2"));
  assert_eq!(noted("edition-v2.starts"), "x");
  assert_eq!(ask("garden/tell").await, "v2");
  until("the old helper and its folder to go", || async {
    !alive(&old) && !fs::exists(&old_dir).unwrap()
  })
  .await;
}

// The record's end does not wait for the call that holds a retiring helper.
#[tokio::test]
async fn a_record_revoked_while_an_old_helper_waits_on_a_call_ends_both_helpers() {
  let scratch = Scratch::new();
  let root = scratch.data.path().to_path_buf();
  let (host, token) = editions(&scratch).await;
  let (at, held) = (&host, token.as_str());
  let ask =
    move |entry: &'static str| async move { text(&through(at, held, "call", entry, json!({})).await) };
  let noted = |file: &str| fs::read_to_string(root.join(file)).unwrap();

  assert_eq!(ask("garden/ask").await, "v1");

  let (old, old_dir) = (noted("edition-v1.pid"), noted("edition-v1.dir"));
  let (started, released) = (root.join("ask.started"), root.join("ask.released"));
  let holding = json!({ "started": started, "released": released });
  let (_, ()) = tokio::join!(through(at, held, "call", "garden/ask", holding), async {
    until("the held call's start", || async { started.exists() }).await;
    put_edition(&root, "v2");
    until("the newer helper's answer", move || async move { ask("garden/ask").await == "v2" }).await;

    let new = noted("edition-v2.pid");

    assert!(alive(&old) && alive(&new));

    let path = format!("/tool-sessions/{held}");
    let revoking = control(at, Method::DELETE, &path, Some(&at.issuer), None);
    let revoked = tokio::time::timeout(Duration::from_secs(10), revoking)
      .await
      .expect("the revoke did not return");

    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    until("both helpers and the old folder to go", || async {
      !alive(&old) && !alive(&new) && !fs::exists(&old_dir).unwrap()
    })
    .await;
    fs::write(&released, "").unwrap();
  });
}

// A tool whose every call says it started, then waits for its release; its second entry declares it does not hold the
// host's stop, and its calls share a helper.
const HOLDER_MANIFEST: &str = r#"
[tool]
name = "holder"
protocol = 1
language = "python"
run = ["python3", "holder.py"]
shared = ["keeper"]

[[entry]]
namespace = "garden"
name = "hold"
description = "Holds until it is released."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "hold_past_stop"
description = "Holds until it is released, and does not hold the host's stop."
input = "any.json"
capabilities = ["garden.read"]
ends_at_stop = true
hints = { read_only = true }
"#;

const KEEPER_MANIFEST: &str = "[tool]\nname = \"keeper\"\nprotocol = 1\nrun = [\"python3\", \"keeper.py\"]\n\n[helper]\ndescription = \"Says when it is asked to end.\"\n";

const KEEPER_SCRIPT: &str = r#"
import json, os, signal, socket, sys

handed = json.load(sys.stdin)

def ended(*_):
    open(os.environ["KEEPER_ASKED"], "w").write("asked")
    sys.exit(0)

signal.signal(signal.SIGTERM, ended)
listener = socket.socket(socket.AF_UNIX)
listener.bind(handed["socket"])
listener.listen()
print("listening", flush=True)

while True:
    listener.accept()[0].close()
"#;

// An external stdio MCP server whose one tool holds as the holder does.
const OUTER_SERVER: &str = r#"
import json, os, sys, time

def say(message):
    print(json.dumps(dict(message, jsonrpc="2.0")), flush=True)

for line in sys.stdin:
    asked = json.loads(line)
    if "id" not in asked:
        continue
    method, params = asked.get("method"), asked.get("params") or {}
    if method == "initialize":
        say({"id": asked["id"], "result": {"protocolVersion": params["protocolVersion"],
             "capabilities": {"tools": {}}, "serverInfo": {"name": "outer", "version": "1"}}})
    elif method == "tools/list":
        say({"id": asked["id"], "result": {"tools": [{"name": "hold", "description": "Holds until it is released.",
             "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": True}}]}})
    elif method == "tools/call":
        given = params["arguments"]
        open(given["started"], "w").write(str(os.getpid()))
        while not os.path.exists(given["released"]):
            time.sleep(0.01)
        say({"id": asked["id"], "result": {"content": [{"type": "text", "text": given["say"]}], "isError": False}})
"#;

// "Asked to stop ... the host takes no new call and ends none it holds" (docs/mcp-host.md, 「The host's stop」): calls
// by every road run to their end through the stop, a new connection is refused on each face, a call of an
// `ends_at_stop` entry is ended at once, and the process exits after the last, its helper asked to end first.
#[tokio::test]
async fn a_stop_takes_no_new_call_lets_each_one_in_hand_end_and_exits_after_the_last() {
  let scratch = Scratch::new();
  let root = scratch.data.path().to_path_buf();
  let keeper = root.join("keeper-source");
  let outer = root.join("outer-source");
  let any = r#"{ "type": "object" }"#;

  fs::create_dir_all(&keeper).unwrap();
  fs::write(keeper.join("tool.toml"), KEEPER_MANIFEST).unwrap();
  fs::write(keeper.join("keeper.py"), KEEPER_SCRIPT).unwrap();
  fs::create_dir_all(&outer).unwrap();
  fs::write(outer.join("outer.py"), OUTER_SERVER).unwrap();
  fs::write(
    outer.join("server.toml"),
    format!(
      "name = \"outer\"\nnamespace = \"outer\"\ncapabilities = [\"outer.use\"]\n\n[stdio]\ncommand = [\"python3\", \"{}\"]\n",
      outer.join("outer.py").display()
    ),
  )
  .unwrap();

  for put in [
    vec![keeper.to_str().unwrap()],
    vec!["--mcp", outer.join("server.toml").to_str().unwrap(), "--allow", "outer.use"],
  ] {
    let registered = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
      .arg("--data-root")
      .arg(&root)
      .arg("put")
      .args(&put)
      .output()
      .unwrap();

    assert!(registered.status.success(), "{}", String::from_utf8_lossy(&registered.stderr));
  }

  place(
    &scratch.tools(),
    "holder",
    &[("tool.toml", HOLDER_MANIFEST), ("any.json", any), ("holder.py", HOLDER_SCRIPT)],
  );

  let mut host = scratch.start();
  let keeper_asked = root.join("keeper.asked");
  let token = issue(
    &host,
    &record(
      &["garden.read", "outer.use"],
      json!({
        "namespaces": ["garden", "outer"],
        "variables": { "KEEPER_ASKED": keeper_asked.to_string_lossy() },
      }),
    ),
  )
  .await;

  until("the external server's listing", || async {
    let path = "/namespaces/outer/tools/hold";

    control(&host, Method::GET, path, Some(&host.issuer), None).await.status == StatusCode::OK
  })
  .await;

  assert_eq!(quiet(&scratch, &host), (Some(0), "no tool call in hand\n".to_owned()));

  let started = |call: &str| root.join(format!("{call}.started"));
  let released = |call: &str| root.join(format!("{call}.released"));
  let holding = |call: &str| {
    json!({
      "started": started(call).to_string_lossy(),
      "released": released(call).to_string_lossy(),
      "say": format!("{call} ended"),
    })
  };
  let by_control = |namespace: &str, name: &str, input: Value| {
    let asked = json!({ "namespace": namespace, "name": name, "input": input });
    let (socket, token) = (host.control.clone(), token.clone());

    tokio::spawn(async move {
      request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
    })
  };

  // One call in hand by each road: the control socket, the tools face, an asynchronous call and an external server;
  // and one that does not hold the stop.
  let controlled = by_control("garden", "hold", holding("controlled"));
  let external = by_control("outer", "hold", holding("external"));
  let past_stop = by_control("garden", "hold_past_stop", holding("past-stop"));
  let on_face = tokio::spawn(on_tools_face(
    host.port,
    token.clone(),
    "/mcp/garden",
    json!({
      "jsonrpc": "2.0", "id": 1, "method": "tools/call",
      "params": { "name": "hold", "arguments": holding("on-face") },
    }),
  ));
  let (status, kept) = on_tools_face(
    host.port,
    token.clone(),
    "/use",
    json!({ "tool": "garden/hold", "arguments": holding("kept") }),
  )
  .await;

  assert_eq!(status, StatusCode::OK, "{kept}");

  let kept_end = root.join("use").join(kept["id"].as_str().unwrap());

  until("every call's start", || {
    let all = ["controlled", "external", "past-stop", "on-face", "kept"].map(started);

    async move { all.iter().all(|file| fs::read_to_string(file).is_ok_and(|pid| !pid.is_empty())) }
  })
  .await;

  assert_eq!(issued_ask(&host, Method::GET, "/health").await["callsInHand"], 4);

  let (code, said) = quiet(&scratch, &host);

  assert_eq!(code, Some(1), "{said}");
  assert!(said.starts_with("4 tool calls in hand: "), "{said}");
  assert_eq!(said.matches("garden/hold (gardener, ").count(), 3, "{said}");
  assert!(said.contains("outer/hold (gardener, ") && !said.contains("hold_past_stop"), "{said}");

  // SAFETY: a signal to the host this test started, which has not been waited for, so its pid is its own.
  assert_eq!(unsafe { libc::kill(host.child.id() as i32, libc::SIGTERM) }, 0);

  // The call that does not hold the stop is ended at once and says why, and every face stops listening.
  let cut = past_stop.await.unwrap();
  let said = String::from_utf8_lossy(&cut.body).into_owned();

  assert!(said.contains("the host stopped"), "{said}");
  assert!(!cut.status.is_success(), "{said}");

  let cut_pid = fs::read_to_string(started("past-stop")).unwrap();

  until("the ended call's process to go", || {
    let cut_pid = cut_pid.clone();

    async move { !alive(&cut_pid) }
  })
  .await;
  until("the faces to stop listening", || stopped_listening(&host)).await;

  let (code, said) = quiet(&scratch, &host);

  assert_eq!(code, Some(0));
  assert!(said.contains("could not be read"), "{said}");

  // Each call in hand ends only as it is released, answered to its own caller, the host running through it all.
  assert!(!controlled.is_finished() && !external.is_finished() && !on_face.is_finished());
  assert!(host.child.try_wait().unwrap().is_none());

  fs::write(released("controlled"), "").unwrap();

  let answer: Value = controlled.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "controlled ended");
  assert!(host.child.try_wait().unwrap().is_none());

  fs::write(released("external"), "").unwrap();

  let answer: Value = external.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "external ended");
  assert!(host.child.try_wait().unwrap().is_none());

  fs::write(released("on-face"), "").unwrap();

  let (status, answer) = on_face.await.unwrap();

  assert_eq!(status, StatusCode::OK);
  assert_eq!(text(&answer), "on-face ended");
  assert!(host.child.try_wait().unwrap().is_none());
  assert!(!keeper_asked.exists(), "a helper was ended while a call could still use it");

  fs::write(released("kept"), "").unwrap();

  let mut exited = None;

  until("the host's exit after its last call", || {
    exited = host.child.try_wait().unwrap();

    let done = exited.is_some();

    async move { done }
  })
  .await;

  assert!(exited.unwrap().success());

  let end: Value = serde_json::from_slice(&fs::read(kept_end.join("end.json")).unwrap()).unwrap();

  assert_eq!(end["state"], "done");
  assert!(keeper_asked.exists(), "the helper was not asked to end");
  assert!(!host.control.exists());
}

// A tool whose `linger` never answers of itself, declaring itself unbounded, and whose `relay` calls `linger` through
// its call-back socket; each call says it started.
const LINGERER_MANIFEST: &str = r#"
[tool]
name = "lingerer"
protocol = 1
language = "python"
run = ["python3", "lingerer.py"]

[[entry]]
namespace = "garden"
name = "linger"
description = "Never answers of itself."
input = "any.json"
capabilities = ["garden.read"]
unbounded = true
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "relay"
description = "Calls linger through its call-back socket."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }
"#;

const LINGERER_SCRIPT: &str = r#"
import json, os, socket, sys, time

handed = json.load(sys.stdin)
given = handed["arguments"]
open(given["started"], "w").write(str(os.getpid()))

if handed["entry"] == "garden/relay":
    with socket.socket(socket.AF_UNIX) as line:
        line.connect(handed["callback"])
        asked = {"kind": "call", "entry": "garden/linger", "arguments": given["inner"]}
        line.sendall((json.dumps(asked) + "\n").encode())
        print(line.makefile().readline())
    sys.exit()

time.sleep(3600)
"#;

// One JSON request on the tools face whose connection stands as long as the task asking it: the task aborted, the
// connection closes with no answer read.
fn held_on_tools_face(
  port: u16,
  token: String,
  path: &'static str,
  body: Value,
) -> tokio::task::JoinHandle<()> {
  tokio::spawn(async move {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut link, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();
    let asked = Request::post(path)
      .header("host", "127.0.0.1")
      .header("content-type", "application/json")
      .header("accept", "application/json, text/event-stream")
      .header("mcp-protocol-version", "2025-06-18")
      .header("authorization", format!("Bearer {token}"))
      .body(Full::new(Bytes::from(body.to_string())))
      .unwrap();

    tokio::select! {
      _ = connection => {}
      _ = link.send_request(asked) => {}
    }
  })
}

// The calls `GET /health` names in hand, by entry, each said to be the gardener's.
async fn named_in_hand(host: &Running) -> Vec<String> {
  let health = issued_ask(host, Method::GET, "/health").await;
  let named = health["inHand"].as_array().unwrap();

  assert_eq!(health["callsInHand"], named.len());

  named
    .iter()
    .map(|call| {
      assert_eq!(call["holder"], "gardener", "{call}");
      assert!(call["startedAt"].as_u64().is_some_and(|at| at > 0), "{call}");
      call["entry"].as_str().unwrap().to_owned()
    })
    .collect()
}

// "A call whose caller is gone holds nothing" (docs/mcp-host.md, 「The host's stop」): a call on the tools face whose
// connection closes, the call it made through its call-back socket with it, and an asynchronous call and a control
// request whose record is revoked, each of an unbounded entry but the first, have their processes ended and drop out
// of what `quiet` waits on, which names each while it stands.
#[tokio::test]
async fn a_call_whose_caller_is_gone_is_ended_and_no_longer_held_in_hand() {
  let scratch = Scratch::new();
  let root = scratch.data.path().to_path_buf();
  let started = |call: &str| root.join(format!("{call}.started"));
  let pid_of = |call: &str| fs::read_to_string(started(call)).unwrap_or_default();

  place(
    &scratch.tools(),
    "lingerer",
    &[
      ("tool.toml", LINGERER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("lingerer.py", LINGERER_SCRIPT),
    ],
  );

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;

  // The tools face: the relay's connection closed, the relay and the call it made through its socket end.
  let on_face = held_on_tools_face(
    host.port,
    token.clone(),
    "/mcp/garden",
    json!({
      "jsonrpc": "2.0", "id": 1, "method": "tools/call",
      "params": {
        "name": "relay",
        "arguments": {
          "started": started("relay").to_string_lossy(),
          "inner": { "started": started("relayed").to_string_lossy() },
        },
      },
    }),
  );

  until("the relay and the call it made to start", || {
    let both = [pid_of("relay"), pid_of("relayed")];

    async move { both.iter().all(|pid| !pid.is_empty()) }
  })
  .await;

  assert_eq!(named_in_hand(&host).await, ["garden/relay", "garden/linger"]);

  let (code, said) = quiet(&scratch, &host);

  assert_eq!(code, Some(1), "{said}");
  assert!(said.starts_with("2 tool calls in hand: garden/relay (gardener, "), "{said}");
  assert!(said.contains(", garden/linger (gardener, ") && said.ends_with(")\n"), "{said}");

  on_face.abort();

  for call in ["relay", "relayed"] {
    let pid = pid_of(call);

    until(&format!("the {call} call's process to end"), move || {
      let pid = pid.clone();

      async move { !alive(&pid) }
    })
    .await;
  }

  until("the face's calls to leave the hand", || async { named_in_hand(&host).await.is_empty() }).await;

  // The record revoked: an asynchronous call and a control request under it end, the request answered as cancelled.
  let (status, kept) = on_tools_face(
    host.port,
    token.clone(),
    "/use",
    json!({ "tool": "garden/linger", "arguments": { "started": started("kept").to_string_lossy() } }),
  )
  .await;

  assert_eq!(status, StatusCode::OK, "{kept}");

  let controlled = {
    let asked =
      json!({ "namespace": "garden", "name": "linger", "input": { "started": started("controlled") } });
    let (socket, token) = (host.control.clone(), token.clone());

    tokio::spawn(async move {
      request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
    })
  };

  until("the kept and the controlled calls to start", || {
    let both = [pid_of("kept"), pid_of("controlled")];

    async move { both.iter().all(|pid| !pid.is_empty()) }
  })
  .await;

  assert_eq!(named_in_hand(&host).await.len(), 2);

  let revoked =
    control(&host, Method::DELETE, &format!("/tool-sessions/{token}"), Some(&host.issuer), None).await;

  assert_eq!(revoked.status, StatusCode::NO_CONTENT);

  let cut = tokio::time::timeout(Duration::from_secs(10), controlled)
    .await
    .expect("the controlled call's answer did not come within ten seconds")
    .unwrap();
  let said = String::from_utf8_lossy(&cut.body).into_owned();

  assert_eq!(cut.status, StatusCode::BAD_GATEWAY, "{said}");
  assert!(said.contains("cancelled: its caller is gone"), "{said}");

  for call in ["kept", "controlled"] {
    let pid = pid_of(call);

    until(&format!("the {call} call's process to end"), move || {
      let pid = pid.clone();

      async move { !alive(&pid) }
    })
    .await;
  }

  let id = kept["id"].as_str().unwrap().to_owned();

  until("the kept call's end", || {
    let ended = end_of(&scratch, &id);

    async move { ended.is_some() }
  })
  .await;

  let end = end_of(&scratch, &id).unwrap();

  assert_eq!(end["state"], "cancelled", "{end}");
  assert!(end["summary"].as_str().unwrap().contains("its caller is gone"), "{end}");
  assert!(named_in_hand(&host).await.is_empty());
  assert_eq!(quiet(&scratch, &host), (Some(0), "no tool call in hand\n".to_owned()));
}

// "a second host on the same control socket refuses to start and leaves the first one answering"
#[test]
fn a_second_host_on_the_same_control_socket_refuses_to_start_and_leaves_the_first_one_answering() {
  let scratch = Scratch::new();
  let first = scratch.start();
  let control = scratch.sockets.path().join("control.sock");

  let second = Command::new(env!("CARGO_BIN_EXE_mcp-host"))
    .args(["serve", "--port", "0"])
    .arg("--data-root")
    .arg(scratch.data.path())
    .arg("--control")
    .arg(&control)
    .arg("--tools")
    .arg(scratch.tools())
    .output()
    .unwrap();

  assert!(!second.status.success(), "a second host took the socket");
  assert!(
    String::from_utf8_lossy(&second.stderr).contains("another tool host answers on this socket"),
    "{}",
    String::from_utf8_lossy(&second.stderr)
  );
  assert!(
    std::os::unix::net::UnixStream::connect(&first.control).is_ok(),
    "the first host lost its socket"
  );
}

// "a socket a host that ended left behind is taken by the next host"
#[test]
fn a_socket_a_host_that_ended_left_behind_is_taken_by_the_next_host() {
  let scratch = Scratch::new();
  let control = scratch.sockets.path().join("control.sock");

  drop(std::os::unix::net::UnixListener::bind(&control).unwrap());
  assert!(control.exists(), "the left-behind socket stands");

  let running = scratch.start();

  assert!(std::os::unix::net::UnixStream::connect(&running.control).is_ok());
}

// A tool that leaves a process of a session of its own holding its output, and answers.
const DETACHER_SCRIPT: &str = r#"
import json, subprocess, sys

given = json.load(sys.stdin)["arguments"]
left = subprocess.Popen(["sleep", "600"], start_new_session=True)
open(given["left"], "w").write(str(left.pid))
print(json.dumps({"content": [{"type": "text", "text": "answered"}], "isError": False}))
"#;

const DETACHER_MANIFEST: &str = r#"
[tool]
name = "detacher"
protocol = 1
run = ["python3", "detacher.py"]

[[entry]]
namespace = "garden"
name = "detach"
description = "Leaves a process behind."
input = "any.json"
capabilities = ["garden.read"]
"#;

// The process a test's tool left behind, ended with the test.
struct Left(std::path::PathBuf);

impl Drop for Left {
  fn drop(&mut self) {
    if let Some(pid) = std::fs::read_to_string(&self.0).ok().and_then(|pid| pid.parse().ok()) {
      // SAFETY: the pid of the sleep this test's tool started, which outlives the test unless ended here.
      unsafe { libc::kill(pid, libc::SIGKILL) };
    }
  }
}

// "A call answers as its process ends" (docs/mcp-host.md, 「The host's stop」): a descendant in a session of its own
// that holds the output open neither holds the answer back nor is ended.
#[tokio::test]
async fn a_call_answers_as_its_process_ends_though_a_descendant_holds_its_output() {
  let scratch = Scratch::new();

  place(
    &scratch.tools(),
    "detacher",
    &[
      ("tool.toml", DETACHER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("detacher.py", DETACHER_SCRIPT),
    ],
  );

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;
  let left = Left(scratch.data.path().join("left.pid"));
  let asked =
    json!({ "namespace": "garden", "name": "detach", "input": { "left": left.0.to_string_lossy() } });
  let answered = tokio::time::timeout(
    Duration::from_secs(10),
    control(&host, Method::POST, "/tool-calls", Some(&token), Some(&asked)),
  )
  .await
  .expect("the call did not answer while its descendant held its output");

  assert_eq!(answered.json().unwrap()["result"]["content"][0]["text"], "answered");
  assert!(alive(&std::fs::read_to_string(&left.0).unwrap()), "the descendant was ended");
}

// Whether a host's port refuses and its control socket is gone.
pub(super) async fn stopped_listening(host: &Running) -> bool {
  let tools = TcpStream::connect(("127.0.0.1", host.port)).await;

  tools.is_err_and(|why| why.kind() == std::io::ErrorKind::ConnectionRefused) && !host.control.exists()
}

// The waiter placed, a host started on it and a session that holds its entry.
async fn holding_host(scratch: &Scratch) -> (Running, String) {
  place(
    &scratch.tools(),
    "waiter",
    &[
      ("tool.toml", WAITER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("holder.py", HOLDER_SCRIPT),
    ],
  );

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;

  (host, token)
}

// What a held call is handed: where it says it started, what releases it and what it then says.
fn holding(scratch: &Scratch, call: &str) -> Value {
  let file = |end: &str| scratch.data.path().join(format!("{call}.{end}")).to_string_lossy().into_owned();

  json!({ "started": file("started"), "released": file("released"), "say": format!("{call} ended") })
}

async fn until_started(scratch: &Scratch, call: &str) {
  let started = scratch.data.path().join(format!("{call}.started"));

  until("the call's start", || {
    let written = fs::read_to_string(&started).is_ok_and(|pid| !pid.is_empty());

    async move { written }
  })
  .await;
}

fn release(scratch: &Scratch, call: &str) {
  fs::write(scratch.data.path().join(format!("{call}.released")), "").unwrap();
}

pub(super) async fn exited(host: &mut Running) {
  until("the stopped host's exit", || {
    let exited = host.child.try_wait().unwrap().is_some();

    async move { exited }
  })
  .await;
}

pub(super) fn ask_to_stop(host: &Running) {
  // SAFETY: a signal to the host this test started, which has not been waited for, so its pid is its own.
  assert_eq!(unsafe { libc::kill(host.child.id() as i32, libc::SIGTERM) }, 0);
}

// The hosts' own sockets standing beside the control socket.
fn own_sockets(host: &Running) -> Vec<std::path::PathBuf> {
  fs::read_dir(host.control.parent().unwrap().join("hosts"))
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .collect()
}

// "Every listening socket is given up at once" (docs/mcp-host.md, 「The host's stop」): a second host takes the port
// and the control path while the first still holds a call, and the first's exit takes none of them away.
#[tokio::test]
async fn a_host_started_beside_a_stopping_one_keeps_its_sockets_after_the_first_ends() {
  let scratch = Scratch::new();
  let (mut first, token) = holding_host(&scratch).await;
  let on_face = tokio::spawn(on_tools_face(
    first.port,
    token.clone(),
    "/mcp/garden",
    json!({
      "jsonrpc": "2.0", "id": 1, "method": "tools/call",
      "params": { "name": "wait", "arguments": holding(&scratch, "held") },
    }),
  ));

  until_started(&scratch, "held").await;
  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let second = scratch.start_on(first.port, &[]);

  assert_eq!(second.port, first.port);
  release(&scratch, "held");

  let (_, answer) = on_face.await.unwrap();

  assert_eq!(text(&answer), "held ended");
  exited(&mut first).await;

  let beside = second.control.with_file_name(format!("{}.sock", second.port));

  until("the first host's call to leave the list", || async {
    issued_ask(&second, Method::GET, "/health").await["callsInHand"] == 0
  })
  .await;
  assert!(TcpStream::connect(("127.0.0.1", second.port)).await.is_ok());
  assert!(
    tokio::net::UnixStream::connect(&beside).await.is_ok(),
    "the port's socket was taken away"
  );

  let owned = own_sockets(&second);

  assert_eq!(owned.len(), 1, "{owned:?}");
  assert!(tokio::net::UnixStream::connect(&owned[0]).await.is_ok());
}

// "The serving host lists and cancels what the stopped ones still hold" (docs/mcp-host.md, 「The host's stop」): the
// second host names the first's calls as stopping, and a cancel asked of it ends that call alone.
#[tokio::test]
async fn the_serving_host_lists_a_stopping_hosts_calls_and_cancels_one_of_them() {
  let scratch = Scratch::new();
  let (mut first, token) = holding_host(&scratch).await;
  let held = |call: &str| {
    let asked = json!({ "namespace": "garden", "name": "wait", "input": holding(&scratch, call) });
    let (socket, token) = (first.control.clone(), token.clone());

    tokio::spawn(async move {
      request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
    })
  };
  let cut = held("cut");

  until_started(&scratch, "cut").await;

  let kept = held("kept");

  until_started(&scratch, "kept").await;
  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let second = scratch.start();
  let health = issued_ask(&second, Method::GET, "/health").await;

  assert_eq!(health["callsInHand"], 2, "{health}");
  assert!(
    health["inHand"].as_array().unwrap().iter().all(|call| call["stopping"] == true),
    "{health}"
  );

  let id = health["inHand"][0]["id"].as_str().unwrap().to_owned();
  let (instance, _) = id.rsplit_once('-').unwrap();
  let its_socket = second.control.with_file_name("hosts").join(format!("{instance}.sock"));
  let refused = request(&its_socket, Method::GET, "/calls", Some(&token), None).await.unwrap();

  assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "a session's token reads no host's own socket");

  let path = format!("/calls/{id}/cancel");
  let ended = control(&second, Method::POST, &path, Some(&second.issuer), None).await;

  assert_eq!(ended.status, StatusCode::OK, "{}", String::from_utf8_lossy(&ended.body));

  let answer = cut.await.unwrap();

  assert_eq!(answer.status, StatusCode::BAD_GATEWAY);
  assert!(!kept.is_finished());

  let again = control(&second, Method::POST, &path, Some(&second.issuer), None).await;

  assert_eq!(again.status, StatusCode::NOT_FOUND);

  release(&scratch, "kept");

  let answer = kept.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "kept ended");
  exited(&mut first).await;
  until("the first host's calls to leave the list", || async {
    issued_ask(&second, Method::GET, "/health").await["callsInHand"] == 0
  })
  .await;
}

// "takes away a socket that refuses the connection" (docs/mcp-host.md, 「The host's stop」): what a killed host left
// is gone by the time the next one serves.
#[test]
fn the_socket_a_killed_host_left_is_taken_away_by_the_next_host() {
  let scratch = Scratch::new();
  let mut first = scratch.start();
  let left = own_sockets(&first);

  first.child.kill().unwrap();
  first.child.wait().unwrap();
  assert!(left.iter().all(|socket| socket.exists()));

  let second = scratch.start();
  let owned = own_sockets(&second);

  assert_eq!(owned.len(), 1, "{owned:?}");
  assert!(!left.contains(&owned[0]));
}

// A held call of the waiter under `token`, asked on the control socket.
fn held_call(scratch: &Scratch, host: &Running, token: &str, call: &str) -> tokio::task::JoinHandle<Reply> {
  let asked = json!({ "namespace": "garden", "name": "wait", "input": holding(scratch, call) });
  let (socket, token) = (host.control.clone(), token.to_owned());

  tokio::spawn(async move {
    request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
  })
}

// The placed versions of the registry's waiter.
fn waiter_versions(scratch: &Scratch) -> Vec<PathBuf> {
  fs::read_dir(scratch.data.path().join("tool-host/tools/waiter"))
    .into_iter()
    .flatten()
    .map(|entry| entry.unwrap().path())
    .collect()
}

// "no version is taken away while a stopped host stands" (docs/registry.md, 「Versions」): the second host leaves the
// version the first's call runs in, and takes it away once the first has ended.
#[tokio::test]
async fn a_version_a_stopping_hosts_call_uses_stays_until_that_host_ends() {
  let scratch = Scratch::new();
  let source = scratch.data.path().join("waiter-source");

  fs::create_dir_all(&source).unwrap();
  fs::write(source.join("tool.toml"), WAITER_MANIFEST).unwrap();
  fs::write(source.join("any.json"), r#"{ "type": "object" }"#).unwrap();
  fs::write(source.join("holder.py"), HOLDER_SCRIPT).unwrap();

  let registry = |words: &[&str]| {
    let done = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
      .arg("--data-root")
      .arg(scratch.data.path())
      .args(words)
      .output()
      .unwrap();

    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
  };
  let mut first = scratch.start();

  registry(&["put", source.to_str().unwrap(), "--allow", "garden.read"]);

  let token = issue(&first, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;
  let (at, held) = (&first, token.as_str());

  until("the waiter", move || async move { book(at, held).await.contains("garden/wait") }).await;

  let call = held_call(&scratch, &first, &token, "used");

  until_started(&scratch, "used").await;
  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let version = waiter_versions(&scratch);

  assert_eq!(version.len(), 1, "{version:?}");
  registry(&["take", "waiter"]);

  let second = scratch.start();

  assert!(version[0].exists(), "the second host took away a version in use");
  release(&scratch, "used");

  let answer = call.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "used ended");
  exited(&mut first).await;
  until("the version to be taken away", || async { waiter_versions(&scratch).is_empty() }).await;
  drop(second);
}

// "A stopping host hears a session taken back" (docs/mcp-host.md, 「The host's stop」): revoked on the second host,
// the session's call in the first ends and the other session's call goes on.
#[tokio::test]
async fn a_session_revoked_on_the_serving_host_ends_its_call_in_the_stopping_one() {
  let scratch = Scratch::new();
  let (mut first, revoked) = holding_host(&scratch).await;
  let other = issue(&first, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;
  let cut = held_call(&scratch, &first, &revoked, "cut");

  until_started(&scratch, "cut").await;

  let kept = held_call(&scratch, &first, &other, "kept");

  until_started(&scratch, "kept").await;
  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let second = scratch.start();
  let path = format!("/tool-sessions/{revoked}");
  let gone = control(&second, Method::DELETE, &path, Some(&second.issuer), None).await;

  assert!(gone.status.is_success(), "{}", String::from_utf8_lossy(&gone.body));

  let answer = cut.await.unwrap();

  assert_eq!(answer.status, StatusCode::BAD_GATEWAY);
  assert!(!kept.is_finished());
  release(&scratch, "kept");

  let answer = kept.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "kept ended");
  exited(&mut first).await;
}
