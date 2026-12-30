//! What the crate's tests share: a scratch data root with the host that reads it, a session record, the command,
//! one request on the tools face and the console's bundle.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use http::{Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use mcp_host::async_calls::{AsyncCalls, WakeTries};
use mcp_host::catalogue::Bundle;
use mcp_host::handler::Host;
use mcp_host::placed::Placed;
use mcp_host::records::Records;
use mcp_host::registry::Registry;
use mcp_host::server;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};

pub const SCHEMA: &str = r#"{ "type": "object", "properties": { "text": { "type": "string" } } }"#;
pub const MODULE: &str = "export default { routes: [] };\n";

pub struct Scratch {
  pub dir: TempDir,
  // Sockets are bound under a short path of their own.
  pub sockets: TempDir,
}

impl Scratch {
  pub fn new() -> Self {
    Self {
      dir: tempfile::tempdir().unwrap(),
      sockets: tempfile::Builder::new().prefix("mt").tempdir_in("/tmp").unwrap(),
    }
  }

  pub fn data(&self) -> PathBuf {
    self.dir.path().join("data")
  }

  pub fn registry(&self) -> Registry {
    Registry::of(&self.data())
  }

  pub fn runner_socket(&self) -> PathBuf {
    self.sockets.path().join("runner.sock")
  }

  // A host serving the registry alone, its catalogue read once.
  pub fn host(&self) -> Arc<Host> {
    self.host_over(None)
  }

  // The host reading `tools` for its platform tools beside the registry.
  pub fn host_over(&self, tools: Option<PathBuf>) -> Arc<Host> {
    let relay = vec![env!("CARGO_BIN_EXE_bmo-pocket").to_owned(), "relay".to_owned()];
    let placed = Placed::new(tools, self.sockets.path().to_owned())
      .registered(self.registry())
      .relayed_by(relay);

    placed.reread();

    Arc::new(Host {
      placed: Arc::new(placed),
      pass_env: Vec::new(),
      drain: mcp_host::drain::Drain::default(),
      upstreams: Default::default(),
      earlier: mcp_host::standing::Earlier::default(),
      account: Default::default(),
    })
  }

  // `bmo-pocket` run on the scratch data root, answering its exit code, what it said and why it refused.
  pub fn pocket(&self, words: &[&str]) -> (i32, String, String) {
    let ran = pocket_command(&self.data()).args(words).output().unwrap();

    (
      ran.status.code().unwrap_or(-1),
      String::from_utf8_lossy(&ran.stdout).into_owned(),
      String::from_utf8_lossy(&ran.stderr).into_owned(),
    )
  }
}

// `bmo-pocket` on the data root given, taking no account service or tool source from the environment.
pub fn pocket_command(data: &Path) -> Command {
  let mut command = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"));

  command.arg("--data-root").arg(data);

  for name in ["WEB_ADDRESS", "WEB_TOKEN", "WEB_TOKEN_FILE", "BMO_POCKET_SOURCE"] {
    command.env_remove(name);
  }

  command
}

// A session record: the holder `tester` with nothing held, unless `more` says otherwise.
pub fn session(more: Value) -> bmo_tool::Session {
  let mut record = json!({ "holderName": "tester", "namespaces": [], "capabilities": [], "grants": [] });

  record.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
  serde_json::from_value(record).unwrap()
}

// The first text of a tool's result.
pub fn text(result: &Value) -> String {
  result["content"][0]["text"].as_str().unwrap_or_default().to_owned()
}

// The tools face served in this process for the records, on a port of its own.
pub async fn serve_tools(records: Arc<Records>, host: Arc<Host>) -> u16 {
  let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
  let port = listener.local_addr().unwrap().port();
  let calls = AsyncCalls::new(std::env::temp_dir().join("mcp-host-calls"), WakeTries::default());
  let app = server::tools(records, host, Arc::new(calls));

  tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
  port
}

// One JSON-RPC request to a namespace of the tools face, answered as its status and the bytes it sent back.
pub async fn rpc(
  port: u16,
  token: &str,
  namespace: &str,
  method: &str,
  params: Value,
) -> (StatusCode, Bytes) {
  let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
  let (mut link, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();

  tokio::spawn(connection);

  let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
  let asked = Request::post(format!("/mcp/{namespace}"))
    .header("host", "127.0.0.1")
    .header("content-type", "application/json")
    .header("accept", "application/json, text/event-stream")
    .header("mcp-protocol-version", "2025-06-18")
    .header("authorization", format!("Bearer {token}"))
    .body(Full::new(Bytes::from(body.to_string())))
    .unwrap();
  let response = link.send_request(asked).await.unwrap();
  let status = response.status();

  (status, response.into_body().collect().await.unwrap().to_bytes())
}

// A personal app's bundle: `tool.toml` naming one entry `my/<entry>`, its schema, and its code, with what `more`
// adds to the manifest.
pub fn bundle(name: &str, entry: &str, more: &str) -> Bundle {
  let manifest = format!(
    "[tool]\nname = \"{name}\"\nprotocol = 1\nrun = [\"./run.sh\"]\n\n[[entry]]\nnamespace = \"my\"\nname = \"{entry}\"\ntitle = \"Weekly summary\"\ndescription = \"Sums up the week.\"\ninput = \"input.json\"\ncapabilities = [\"my.own\"]\n{more}"
  );

  Bundle {
    pictures: None,
    files: BTreeMap::from([
      ("tool.toml".to_owned(), manifest),
      ("input.json".to_owned(), SCHEMA.to_owned()),
      ("run.sh".to_owned(), "#!/bin/sh\necho '{}'\n".to_owned()),
    ]),
  }
}

// The one release of bmo-ui `console/vendor/` holds, and the version its file is named by.
pub fn vendored_release() -> (PathBuf, String) {
  let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../console/vendor");
  let mut releases: Vec<PathBuf> = std::fs::read_dir(&vendor)
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .filter(|path| {
      path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("bmo-ui-"))
    })
    .collect();

  assert_eq!(releases.len(), 1, "console/vendor/ holds one release of bmo-ui: {releases:?}");
  let release = releases.remove(0);
  let name = release.file_name().unwrap().to_str().unwrap();
  let version = name
    .strip_prefix("bmo-ui-")
    .and_then(|rest| rest.strip_suffix(".tgz"))
    .unwrap()
    .to_owned();

  (release, version)
}

// A console bundle folder as the build of `console/` writes it, on the layer `console/vendor/` holds.
pub fn console_bundle() -> TempDir {
  let folder = tempfile::tempdir().unwrap();
  let (_, layer) = vendored_release();

  std::fs::write(folder.path().join("module.js"), MODULE).unwrap();
  std::fs::write(folder.path().join("style.css"), ".pocket {}\n").unwrap();
  std::fs::write(folder.path().join("words.json"), r#"{"en":{"pocket":{"title":{"screen":"Tools"}}}}"#)
    .unwrap();
  std::fs::write(folder.path().join("layer.json"), json!({ "layer": layer }).to_string()).unwrap();

  folder
}
