//! A stand-in tool placed under a tools root, the host serving it in this process, and its control socket served on a
//! socket of the test's own, and its console face or its tools face on a port of the test's own, for the control
//! socket's, the console face's and the schedules' tests.

use std::path::PathBuf;
use std::sync::Arc;

use bmo_console_face::ConsoleFace;
use bmo_tool::manifest::{MANIFEST, PLACED};
use bmo_tool::{Granted, Session};
use mcp_host::account::Account;
use mcp_host::async_calls::{AsyncCalls, WakeTries};
use mcp_host::catalogue::upstreams::Upstreams;
use mcp_host::handler::Host;
use mcp_host::placed::Placed;
use mcp_host::records::Records;
use mcp_host::registry::Registry;
use mcp_host::schedule::Schedules;
use mcp_host::server::{self, Screen};
use serde_json::Value;
use tempfile::TempDir;
use tokio::net::UnixListener;

// The stand-in's executable: it keeps what each call was handed beside itself, then breaks for `broken`, stands until
// it is ended for the text `hold`, answers a failed result for the text `fail`, and says the text back otherwise.
pub const SCRIPT: &str = r#"
import json, os, signal, sys

handed = json.load(sys.stdin)
kept = {
    "entry": handed["entry"],
    "arguments": handed["arguments"],
    "holderName": handed["session"]["holderName"],
    "capabilities": handed["session"]["capabilities"],
    "grants": handed["session"]["grants"],
    "scheduledAt": os.environ.get("BMO_SCHEDULED_AT"),
}

with open("handed.jsonl", "a") as kept_file:
    kept_file.write(json.dumps(kept) + "\n")

if handed["entry"] == "notes/broken":
    print("it broke", file=sys.stderr)
    sys.exit(3)

text = handed["arguments"].get("text", "")

if text == "hold":
    signal.pause()

if text == "fail":
    print(json.dumps({"content": [{"type": "text", "text": "it failed"}], "isError": True}))
else:
    print(json.dumps({"content": [{"type": "text", "text": "noted:" + text}], "isError": False}))
"#;

pub const SCHEMA: &str = r#"{ "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"], "additionalProperties": false }"#;

/// The stand-in's manifest: a read-only entry with an icon, a listing line and a schedule; an acting one under a
/// grant; and one for the system alone that breaks.
pub const MANIFEST_TEXT: &str = r#"
[tool]
name = "almanac"
protocol = 1
run = ["python3", "almanac.py"]
timeout = 20

[[entry]]
namespace = "notes"
name = "read_note"
description = "Says the note back."
input = "note.json"
capabilities = ["notes.read"]
hints = { read_only = true }

[entry.facts]
icon = "i-lucide-notebook"

[entry.listing]
line = "read_note: says a note back"

[[entry.schedule]]
cron = "0 7 * * *"
arguments = { text = "morning" }

[[entry]]
namespace = "notes"
name = "write_note"
description = "Keeps a note."
input = "note.json"
capabilities = ["notes.write"]
grant = "notes.keep"

[[entry]]
namespace = "notes"
name = "broken"
description = "Breaks."
input = "note.json"
system = true
hints = { read_only = true }
"#;

pub struct Fixture {
  dir: TempDir,
  // Sockets are bound under a short path of their own, which stands as long as the fixture.
  sockets: TempDir,
  pub host: Arc<Host>,
  /// The asynchronous calls every face the fixture serves keeps, under its own folder.
  pub calls: Arc<AsyncCalls>,
}

impl Fixture {
  /// The stand-in placed with this manifest, and a host that read it once.
  pub fn with(manifest: &str) -> Self {
    Self::judged_by(manifest, Account::default())
  }

  /// The same, the host judging as `account` says.
  pub fn judged_by(manifest: &str, account: Account) -> Self {
    Self::standing(manifest, account, false)
  }

  /// A host with a data root of its own, judging as `account` says: what keeps files there is served.
  pub fn rooted(account: Account) -> Self {
    Self::standing(MANIFEST_TEXT, account, true)
  }

  /// The same host reading repositories, lists and registries at `upstreams`.
  pub fn reading(mut self, upstreams: Upstreams) -> Self {
    Arc::get_mut(&mut self.host).expect("a fixture nothing serves yet").upstreams = upstreams;
    self
  }

  /// The data root of a `rooted` host.
  pub fn data_root(&self) -> PathBuf {
    self.dir.path().join("data")
  }

  fn standing(manifest: &str, account: Account, rooted: bool) -> Self {
    let dir = tempfile::tempdir().unwrap();
    let sockets = tempfile::Builder::new().prefix("ct").tempdir_in("/tmp").unwrap();
    let placed = dir.path().join("tools/almanac").join(PLACED);

    std::fs::create_dir_all(&placed).unwrap();
    std::fs::write(placed.join(MANIFEST), manifest).unwrap();
    std::fs::write(placed.join("note.json"), SCHEMA).unwrap();
    std::fs::write(placed.join("almanac.py"), SCRIPT).unwrap();

    let mut placed = Placed::new(Some(dir.path().join("tools")), sockets.path().to_owned());

    if rooted {
      placed = placed.registered(Registry::of(&dir.path().join("data")));
    }

    placed.reread();

    let host = Arc::new(Host {
      placed: Arc::new(placed),
      pass_env: Vec::new(),
      drain: mcp_host::drain::Drain::default(),
      upstreams: Default::default(),
      earlier: mcp_host::standing::Earlier::default(),
      account,
    });

    let calls = Arc::new(AsyncCalls::new(dir.path().join("calls"), WakeTries::default()));

    Self {
      dir,
      sockets,
      host,
      calls,
    }
  }

  pub fn new() -> Self {
    Self::with(MANIFEST_TEXT)
  }

  /// A record of the namespace `notes` holding these capabilities and grants.
  pub fn session(&self, capabilities: &[&str], grants: &[&str]) -> Session {
    Session {
      holder_name: "tester".to_owned(),
      namespaces: ["notes".to_owned()].into(),
      capabilities: capabilities.iter().map(|one| (*one).to_owned()).collect(),
      grants: grants
        .iter()
        .map(|one| Granted {
          resource: (*one).to_owned(),
        })
        .collect(),
      ..Session::default()
    }
  }

  /// What each call of the stand-in was handed, in order.
  pub fn handed(&self) -> Vec<Value> {
    std::fs::read_to_string(self.dir.path().join("tools/almanac").join(PLACED).join("handed.jsonl"))
      .unwrap_or_default()
      .lines()
      .map(|line| serde_json::from_str(line).unwrap())
      .collect()
  }

  /// The control socket served in this process on a socket of its own, behind `ISSUER`; it ends with the test's
  /// runtime.
  pub fn serve(&self, schedules: Arc<Schedules>) -> PathBuf {
    let records = Arc::new(Records::load(&self.dir.path().join("sessions")).unwrap());

    self.serve_control(records, schedules)
  }

  fn serve_control(&self, records: Arc<Records>, schedules: Arc<Schedules>) -> PathBuf {
    let socket = self.sockets.path().join("control.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let router =
      server::control(records, self.host.clone(), schedules, self.calls.clone(), ISSUER.to_owned());

    tokio::spawn(async move { axum::serve(listener, router).await });
    socket
  }

  /// The control socket, as `serve` serves it, and the console face over the same records on a loopback port of
  /// its own, behind `CONSOLE` and with this face; both end with the test's runtime.
  pub fn serve_with_console(&self, face: ConsoleFace) -> (PathBuf, u16) {
    let records = Arc::new(Records::load(&self.dir.path().join("sessions")).unwrap());
    let schedules = Arc::new(Schedules::default());
    let socket = self.serve_control(records.clone(), schedules.clone());
    let bound = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = bound.local_addr().unwrap().port();

    bound.set_nonblocking(true).unwrap();

    let listener = tokio::net::TcpListener::from_std(bound).unwrap();
    let screen = Screen {
      token: CONSOLE.to_owned(),
      face,
    };
    let router = server::console(records, self.host.clone(), schedules, self.calls.clone(), screen);

    tokio::spawn(async move { axum::serve(listener, router).await });
    (socket, port)
  }
}

impl Fixture {
  /// The control socket, as `serve` serves it, and the tools face over the same records on a loopback port of its
  /// own; both end with the test's runtime.
  pub fn serve_with_tools(&self) -> (PathBuf, u16) {
    let records = Arc::new(Records::load(&self.dir.path().join("sessions")).unwrap());
    let socket = self.serve_control(records.clone(), Arc::new(Schedules::default()));
    let bound = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = bound.local_addr().unwrap().port();

    bound.set_nonblocking(true).unwrap();

    let listener = tokio::net::TcpListener::from_std(bound).unwrap();
    let router = server::tools(records, self.host.clone(), self.calls.clone());

    tokio::spawn(async move { axum::serve(listener, router).await });
    (socket, port)
  }
}

/// The issuer token the fixture's control socket is served behind.
pub const ISSUER: &str = "issuer-token-of-the-fixture";

/// The console token the fixture's console face is served behind.
pub const CONSOLE: &str = "console-token-of-the-fixture";

impl Fixture {
  /// The data root the fixture's asynchronous calls are kept under.
  pub fn calls_root(&self) -> PathBuf {
    self.dir.path().join("calls")
  }

  /// A call kept as the tools face keeps one, its request under the fixture's calls asked at `started_at`, ended
  /// where `end` is given: the state, the summary and when it ended.
  pub fn kept_call(
    &self,
    id: &str,
    (tool, agent, started_at): (&str, &str, i64),
    arguments: Value,
    end: Option<(&str, &str, i64)>,
  ) {
    let place = self.dir.path().join("calls").join(mcp_host::async_calls::FOLDER).join(id);

    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(
      place.join("request.json"),
      serde_json::json!({
        "id": id, "session": "record-of-the-fixture", "tool": tool, "reachedBy": "act", "arguments": arguments,
        "memory": null, "room": -7, "agent": agent, "via": null, "startedAt": started_at,
      })
      .to_string(),
    )
    .unwrap();

    if let Some((state, summary, ended_at)) = end {
      std::fs::write(
        place.join("end.json"),
        serde_json::json!({ "endedAt": ended_at, "state": state, "summary": summary, "wake": { "id": 3 } })
          .to_string(),
      )
      .unwrap();
    }
  }
}
