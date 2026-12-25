//! The tool host as a session meets it: the binary started on a scratch data root, tool sessions issued on its
//! control socket with its issuer token, and the protocol spoken to it over HTTP (docs/mcp-host.md).

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use bmo_pocket_client::transport::{Reply, request};
use http::{HeaderValue, Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpStream;

mod apps;
mod calls;
mod handover;
mod placed;
mod processes;
mod sessions;
mod toolbook;

// A host running on its own data root, with its sockets in a directory short enough to bind.
struct Running {
  child: Child,
  port: u16,
  control: PathBuf,
  issuer: String,
}

impl Drop for Running {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

struct Scratch {
  data: TempDir,
  sockets: TempDir,
}

impl Scratch {
  fn new() -> Self {
    let scratch = Self {
      data: tempfile::tempdir().unwrap(),
      sockets: tempfile::Builder::new().prefix("mh").tempdir_in("/tmp").unwrap(),
    };

    fs::create_dir_all(scratch.calls()).unwrap();
    // No account service stands in these tests, so the host judges nothing by one.
    fs::create_dir_all(scratch.data.path().join("env")).unwrap();
    fs::write(scratch.data.path().join("env/platform-mode"), "standalone\n").unwrap();
    scratch
  }

  // Where a stand-in tool keeps what each request handed it.
  fn calls(&self) -> PathBuf {
    self.data.path().join("calls")
  }

  // The deploy tree's `tools/` standing in, which the host reads and watches.
  fn tools(&self) -> PathBuf {
    self.data.path().join("tools")
  }

  // Where the host keeps its issuer token.
  fn issuer_file(&self) -> PathBuf {
    self.data.path().join("tool-host/issuer-token")
  }

  // What the host said on its standard error.
  fn log(&self) -> String {
    fs::read_to_string(self.data.path().join("host.log")).unwrap_or_default()
  }

  fn start(&self) -> Running {
    self.start_with(&[])
  }

  fn start_with(&self, more: &[&str]) -> Running {
    self.start_on(0, more)
  }

  // A host on this port, its port's socket in the scratch folder beside the control socket.
  fn start_on(&self, port: u16, more: &[&str]) -> Running {
    self.launch("serve", port, more)
  }

  // The same under this verb, `serve` itself or the launcher that runs it.
  fn launch(&self, verb: &str, port: u16, more: &[&str]) -> Running {
    let control = self.sockets.path().join("control.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mcp-host"))
      .args([verb, "--port", &port.to_string()])
      .args(more)
      .arg("--data-root")
      .arg(self.data.path())
      .arg("--control")
      .arg(&control)
      .arg("--tools")
      .arg(self.tools())
      .args(["--settle-ms", "50"])
      .env("BMO_SOCKET_DIR", self.sockets.path())
      .env_remove("BMO_TRANSPORT")
      .env_remove("RECEIVER_ADDRESS")
      .env_remove("RECEIVER_TOKEN")
      .stdout(Stdio::piped())
      .stderr(fs::File::create(self.data.path().join("host.log")).unwrap())
      .spawn()
      .unwrap();
    let mut line = String::new();

    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();

    let port = line
      .split("127.0.0.1:")
      .nth(1)
      .and_then(|rest| rest.split(',').next())
      .and_then(|port| port.parse().ok())
      .unwrap_or_else(|| panic!("the host did not start: {line}\n{}", self.log()));
    let issuer = fs::read_to_string(self.issuer_file()).unwrap().trim().to_owned();

    Running {
      child,
      port,
      control,
      issuer,
    }
  }
}

// The garden's, the queue's and the desk's tools standing in, placed where the host reads them (docs/mcp-host.md,
// 「Placed tools」), each entry by its own name and capability: a garden entry answers with the plot its session's
// variables name, the desk's entry with the desk its session's labels name.
const READERS_MANIFEST: &str = r#"
[tool]
name = "readers"
protocol = 1
language = "python"
run = ["python3", "readers.py"]
timeout = 20

[[entry]]
namespace = "garden"
name = "plant_search"
description = "Finds the plants a word is about, as id and title."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "plant_get"
description = "One plant."
input = "any.json"
capabilities = ["garden.read"]
fills = ["common/page"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "plant_list"
description = "Asked with a bed, that bed's plants. Asked with none, the beds."
manual = "manuals/plant_list.md"
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "plant_impact"
description = "What else a change to one plant would reach."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "queue_list"
description = "The queue in its own order."
input = "any.json"
capabilities = ["queue.read"]
hints = { read_only = true }

[[entry]]
namespace = "desk"
name = "desk_owed"
description = "The pieces still owed a row."
input = "any.json"
capabilities = ["desk.read"]
hints = { read_only = true }

[[entry]]
namespace = "desk"
name = "desk_page"
description = "A page fetched for another tool."
input = "any.json"
system = true
fills = ["common/raster"]

[[line]]
name = "chat"
shown = ["garden/plant_get"]
branches = ["garden/plant_get"]
capabilities = ["garden.read"]

[[line]]
name = "chat"
namespaces = ["desk"]
held = "web.pages"
capabilities = ["desk.read"]
"#;

const READERS_SCRIPT: &str = r#"
import json, os, sys

handed = json.load(sys.stdin)

if handed["entry"].startswith("desk/"):
    said = "owed on " + handed["session"].get("labels", {}).get("desk", "no desk")
else:
    said = "plot/" + os.environ["PLOT"] + "  " + os.environ["PLOT"]

print(json.dumps({"content": [{"type": "text", "text": said}], "isError": False}))
"#;

// The manual the readers' plant_list names, in a folder of the tool's own.
const PLANT_LIST_MANUAL: &str = "# plant_list\n\nPass `bed`, a bed's name, for that bed's plants.\n";

// The stand-in readers placed in the tree a host about to start reads.
fn place_readers(scratch: &Scratch) {
  place(
    &scratch.tools(),
    "readers",
    &[
      ("tool.toml", READERS_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("manuals/plant_list.md", PLANT_LIST_MANUAL),
      ("readers.py", READERS_SCRIPT),
    ],
  );
}

// Every namespace the stand-ins declare, which a record names unless `more` says otherwise.
const NAMESPACES: [&str; 6] = ["desk", "echoes", "garden", "notes", "papers", "web"];

// The entries a holder's sessions are shown by name, as the issuer of their records resolves them: a gardener three
// garden entries, a scribe a filing and a reading entry, and every other holder none.
fn shown_by(holder: &str) -> Value {
  match holder {
    "gardener" => json!(["garden/plant_get", "garden/plant_impact", "garden/plant_search"]),
    "scribe" => json!(["notes/note_add", "notes/status"]),
    _ => json!([]),
  }
}

// A record as its issuer asks for it, a gardener's holding no grant and shown by name what its holder's sessions
// are, unless `more` says otherwise.
fn record(capabilities: &[&str], more: Value) -> Value {
  let mut said = json!({ "holderName": "gardener", "namespaces": NAMESPACES, "capabilities": capabilities, "grants": [] });

  said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());

  if said.get("shown").is_none() {
    said["shown"] = shown_by(said["holderName"].as_str().unwrap());
  }

  said
}

// One request on the control socket, with the token where one is given.
async fn control(
  host: &Running,
  method: Method,
  path: &str,
  token: Option<&str>,
  body: Option<&Value>,
) -> Reply {
  request(&host.control, method, path, token, body).await.unwrap()
}

// One request on the control socket with the issuer token, its answer read as JSON.
async fn issued_ask(host: &Running, method: Method, path: &str) -> Value {
  let reply = control(host, method, path, Some(&host.issuer), None).await;

  assert_eq!(reply.status, StatusCode::OK, "{}", String::from_utf8_lossy(&reply.body));
  reply.json().unwrap()
}

async fn issue(host: &Running, session: &Value) -> String {
  let reply = control(host, Method::POST, "/tool-sessions", Some(&host.issuer), Some(session)).await;

  assert_eq!(reply.status, StatusCode::CREATED, "{}", String::from_utf8_lossy(&reply.body));
  reply.json().unwrap()["token"].as_str().unwrap().to_owned()
}

// One JSON-RPC request to a namespace, with the token where one is given.
async fn rpc(
  host: &Running,
  token: Option<&str>,
  namespace: &str,
  method: &str,
  params: Value,
) -> (StatusCode, Value) {
  rpc_on("2025-06-18", host, token, namespace, method, params).await
}

// The same request from a client on another revision of the protocol.
async fn rpc_on(
  revision: &str,
  host: &Running,
  token: Option<&str>,
  namespace: &str,
  method: &str,
  params: Value,
) -> (StatusCode, Value) {
  let authorization = token.map(|token| HeaderValue::from_str(&format!("Bearer {token}")).unwrap());

  rpc_authorised(revision, host, authorization, namespace, method, params).await
}

// The same request carrying `authorization` as its `Authorization` header, whatever it reads as, where one is given.
async fn rpc_authorised(
  revision: &str,
  host: &Running,
  authorization: Option<HeaderValue>,
  namespace: &str,
  method: &str,
  params: Value,
) -> (StatusCode, Value) {
  let stream = TcpStream::connect(("127.0.0.1", host.port)).await.unwrap();
  let (mut link, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();

  tokio::spawn(connection);

  let mut params = params;

  // From the 2026 revision a request stands alone and says who asks in its own `_meta`.
  if revision.starts_with("2026") {
    params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": revision, "io.modelcontextprotocol/clientCapabilities": {} });
  }

  let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
  let mut asked = Request::post(format!("/mcp/{namespace}"))
    .header("host", "127.0.0.1")
    .header("content-type", "application/json")
    .header("accept", "application/json, text/event-stream")
    .header("mcp-protocol-version", revision)
    .header("mcp-method", method);

  if let Some(name) = params["name"].as_str() {
    asked = asked.header("mcp-name", name);
  }

  if let Some(authorization) = authorization {
    asked = asked.header("authorization", authorization);
  }

  let response = link
    .send_request(asked.body(Full::new(Bytes::from(body.to_string()))).unwrap())
    .await
    .unwrap();
  let status = response.status();
  let bytes = response.into_body().collect().await.unwrap().to_bytes();

  (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn called(host: &Running, token: &str, namespace: &str, tool: &str, arguments: Value) -> Value {
  rpc(
    host,
    Some(token),
    namespace,
    "tools/call",
    json!({ "name": tool, "arguments": arguments }),
  )
  .await
  .1
}

fn text(answer: &Value) -> String {
  answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned()
}

async fn listed(host: &Running, token: &str, namespace: &str) -> Vec<String> {
  let (_, answer) = rpc(host, Some(token), namespace, "tools/list", json!({})).await;

  answer["result"]["tools"]
    .as_array()
    .unwrap()
    .iter()
    .map(|tool| tool["name"].as_str().unwrap().to_owned())
    .collect()
}

// What the stand-in readings answer every call with, and the one procedure the stand-in procedures serve.
const CARRIED: &str = "carried";

// What the stand-in procedures were handed, one request each, oldest first.
fn handed(scratch: &Scratch) -> Vec<Value> {
  let mut calls: Vec<PathBuf> = fs::read_dir(scratch.calls())
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .filter(|path| path.extension().is_some_and(|extension| extension == "in"))
    .collect();

  calls.sort();
  calls
    .into_iter()
    .map(|path| serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap())
    .collect()
}

// A placed filing entry, under a name a scribe's record shows: it carries a grant, a bundle's narrower form and the
// record its call leaves, and its executable answers every call alike.
const FILER_MANIFEST: &str = r#"
[tool]
name = "filer"
protocol = 1
language = "python"
run = ["python3", "filer.py"]
timeout = 20

[[entry]]
namespace = "notes"
name = "note_add"
description = "Files a row."
input = "note_add.json"
capabilities = ["notes.use"]
grant = "notes.file"

[entry.bundle."notes.brief"]
shown = ["title", "text"]
required = ["title", "text"]

[entry.facts]
record = "note-add"
"#;

const FILING_SCHEMA: &str = r#"{ "type": "object", "properties": { "title": { "type": "string" }, "text": { "type": "string" }, "scope": { "type": "integer" } }, "required": ["title"], "additionalProperties": false }"#;

const FILED: &str = "filed";

const FILER_SCRIPT: &str = r#"
import json, sys

json.load(sys.stdin)
print(json.dumps({"content": [{"type": "text", "text": "filed"}], "isError": False}))
"#;

fn place_filer(scratch: &Scratch) {
  place(
    &scratch.tools(),
    "filer",
    &[
      ("tool.toml", FILER_MANIFEST),
      ("note_add.json", FILING_SCHEMA),
      ("filer.py", FILER_SCRIPT),
    ],
  );
}

// Placed readings: `status`, which a scribe's record shows, and `history`, which no record shows, each read-only and
// answering with the reading's object; its executable answers every call alike.
const READINGS_MANIFEST: &str = r#"
[tool]
name = "readings"
protocol = 1
language = "python"
run = ["python3", "readings.py"]
timeout = 20

[[entry]]
namespace = "notes"
name = "status"
description = "The live work, as it stands."
input = "status.json"
output = "reading.json"
capabilities = ["notes.use"]
hints = { read_only = true }

[[entry]]
namespace = "notes"
name = "history"
description = "The history, newest first."
input = "history.json"
output = "reading.json"
capabilities = ["notes.use"]
hints = { read_only = true }
"#;

const READINGS_SCRIPT: &str = r#"
import json, sys

json.load(sys.stdin)
print(json.dumps({"content": [{"type": "text", "text": "carried"}], "isError": False}))
"#;

fn place_readings(scratch: &Scratch) {
  place(
    &scratch.tools(),
    "readings",
    &[
      ("tool.toml", READINGS_MANIFEST),
      (
        "status.json",
        r#"{ "type": "object", "properties": { "full": { "type": "boolean" } }, "additionalProperties": false }"#,
      ),
      (
        "history.json",
        r#"{ "type": "object", "properties": { "scope": { "type": "integer" }, "limit": { "type": "integer" }, "full": { "type": "boolean" } }, "additionalProperties": false }"#,
      ),
      (
        "reading.json",
        r#"{ "type": "object", "properties": { "lines": { "type": "array", "items": { "type": "string" } } }, "required": ["lines"] }"#,
      ),
      ("readings.py", READINGS_SCRIPT),
    ],
  );
}

// The tools a session is shown, each by the schema of the form it holds.
async fn shown(host: &Running, token: &str) -> Vec<(String, Value)> {
  rpc(host, Some(token), "notes", "tools/list", json!({})).await.1["result"]["tools"]
    .as_array()
    .unwrap()
    .iter()
    .map(|tool| (tool["name"].as_str().unwrap().to_owned(), tool["inputSchema"].clone()))
    .collect()
}

// A placed tool's folder (docs/mcp-host.md, 「Placed tools」): written beside where it is placed, then put in
// place in one rename, as the deployment places one.
fn place(tools: &Path, folder: &str, files: &[(&str, &str)]) {
  let staged = tools.join(folder).join(".placing");

  fs::create_dir_all(&staged).unwrap();

  for (name, text) in files {
    let file = staged.join(name);

    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
  }

  fs::rename(&staged, tools.join(folder).join(".placed")).unwrap();
}

// Waits, ten seconds at most, for a condition the host's reading or a process's end makes true.
async fn until<F: std::future::Future<Output = bool>>(what: &str, mut check: impl FnMut() -> F) {
  for _ in 0..200 {
    if check().await {
      return;
    }

    tokio::time::sleep(Duration::from_millis(50)).await;
  }

  panic!("{what} did not come within ten seconds");
}

async fn book(host: &Running, token: &str) -> String {
  text(&called(host, token, "toolbook", "list", json!({})).await)
}

async fn through(host: &Running, token: &str, proxy: &str, tool: &str, arguments: Value) -> Value {
  called(host, token, "toolbook", proxy, json!({ "tool": tool, "arguments": arguments })).await
}

// The echo tool: every entry it declares answered by one script reading the call on standard input.
const ECHO_MANIFEST: &str = r#"
[tool]
name = "echo"
protocol = 1
language = "python"
run = ["python3", "echo.py"]
timeout = 20

[[entry]]
namespace = "garden"
name = "echo_back"
description = "Says the text back. Then more."
input = "echo.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "notes"
name = "echo_note"
description = "Notes the text."
input = "note.json"
capabilities = ["notes.use"]
grant = "notes.echo"

[entry.facts]
icon = "i-lucide-notebook"

[[entry]]
namespace = "garden"
name = "echo_hidden"
description = "Shown to a web reader alone."
input = "echo.json"
capabilities = ["web.read"]
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "echo_quiet"
description = "Says the text back to the system alone."
input = "echo.json"
system = true
hints = { read_only = true }

[[entry]]
namespace = "garden"
name = "echo_broken"
description = "Ends badly."
input = "echo.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[[entry]]
namespace = "web"
name = "echo_page"
description = "Reads a page of example.org."
input = "echo.json"
capabilities = ["garden.read"]
hints = { read_only = true }

[entry.claims]
hosts = ["example.org"]

[entry.listing]
line = "echo_page: a page of example.org"

[entry.facts.lists.sites]
site = "example.org"
reads = ["example.org"]

[[entry]]
namespace = "echoes"
name = "echo_far"
description = "Stands in a namespace of its own."
input = "echo.json"
capabilities = ["garden.read"]
hints = { read_only = true }
"#;

const ECHO_SCHEMA: &str = r#"{ "type": "object", "properties": { "text": { "type": "string" }, "via": { "type": "string" }, "with": { "type": "object" }, "claim": { "type": "string" }, "hold": { "type": "string" } }, "required": ["text"], "additionalProperties": false }"#;

const NOTE_SCHEMA: &str =
  r#"{ "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] }"#;

const ECHO_SCRIPT: &str = r#"
import json, socket, sys, time

handed = json.load(sys.stdin)

def back(asked):
    with socket.socket(socket.AF_UNIX) as line:
        line.connect(handed["callback"])
        line.sendall((json.dumps(asked) + "\n").encode())
        return json.loads(line.makefile().readline())

if handed["kind"] == "claim":
    page = {"page": handed["address"]} if "example.org" in handed["address"] else None
    print(json.dumps({"arguments": page}))
    sys.exit()

entry, arguments = handed["entry"], handed["arguments"]

if "hold" in arguments:
    import subprocess
    held = subprocess.Popen(["sleep", "60"])
    with open(arguments["hold"], "w") as written:
        written.write(str(held.pid))
    time.sleep(30)

if entry.endswith("echo_broken"):
    print("it broke", file=sys.stderr)
    sys.exit(3)

said = handed["session"]["holderName"] + ":" + arguments["text"]

if "via" in arguments:
    said += " via " + back({"kind": "call", "entry": arguments["via"], "arguments": arguments.get("with", {})})["content"][0]["text"]

if "claim" in arguments:
    said += " claimed " + json.dumps(back({"kind": "claim", "address": arguments["claim"]}), sort_keys=True)

print(json.dumps({"content": [{"type": "text", "text": said}], "isError": False}))
"#;

// Whether a process of this id still runs.
fn alive(pid: &str) -> bool {
  Path::new("/proc").join(pid.trim()).exists()
}

const HOLDER_SCRIPT: &str = r#"
import json, os, sys, time

given = json.load(sys.stdin)["arguments"]
open(given["started"], "w").write(str(os.getpid()))

while not os.path.exists(given["released"]):
    time.sleep(0.01)

print(json.dumps({"content": [{"type": "text", "text": given["say"]}], "isError": False}))
"#;

// One JSON request on the tools face, on a connection of its own, with what it answered.
async fn on_tools_face(port: u16, token: String, path: &str, body: Value) -> (StatusCode, Value) {
  tools_face(port, token, Method::POST, path, body.to_string()).await
}

async fn tools_face(
  port: u16,
  token: String,
  method: Method,
  path: &str,
  body: String,
) -> (StatusCode, Value) {
  let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
  let (mut link, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();

  tokio::spawn(connection);

  let asked = Request::builder()
    .method(method)
    .uri(path)
    .header("host", "127.0.0.1")
    .header("content-type", "application/json")
    .header("accept", "application/json, text/event-stream")
    .header("mcp-protocol-version", "2025-06-18")
    .header("authorization", format!("Bearer {token}"))
    .body(Full::new(Bytes::from(body)))
    .unwrap();
  let response = link.send_request(asked).await.unwrap();
  let status = response.status();
  let bytes = response.into_body().collect().await.unwrap().to_bytes();

  (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

// `bmo-pocket quiet` against this host: its exit and what it said.
fn quiet(scratch: &Scratch, host: &Running) -> (Option<i32>, String) {
  let said = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
    .arg("--data-root")
    .arg(scratch.data.path())
    .arg("quiet")
    .env("BMO_MCP_HOST_SOCKET", &host.control)
    .output()
    .unwrap();

  (said.status.code(), String::from_utf8_lossy(&said.stdout).into_owned())
}

// The end kept for the call `id`, where one stands.
fn end_of(scratch: &Scratch, id: &str) -> Option<Value> {
  serde_json::from_slice(&fs::read(scratch.data.path().join("use").join(id).join("end.json")).ok()?).ok()
}
