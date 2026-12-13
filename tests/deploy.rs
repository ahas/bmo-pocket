//! The deployment's health probe as `testbed.toml` declares it, run against a stand-in control socket: under the
//! testbed's own key, and once more under the issuer token where the host refuses the key or no key stands.

use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::process::Command;

fn health() -> String {
  let declared: toml::Table =
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("testbed.toml"))
      .unwrap()
      .parse()
      .unwrap();

  declared["deploy"]["health"].as_str().unwrap().to_owned()
}

// A control socket that answers the bearers named and refuses every other 403, each bearer heard kept in order.
fn serve(socket: &Path, taken: &'static [&'static str]) -> Arc<Mutex<Vec<String>>> {
  let listener = UnixListener::bind(socket).unwrap();
  let heard: Arc<Mutex<Vec<String>>> = Arc::default();
  let kept = heard.clone();

  tokio::spawn(async move {
    while let Ok((stream, _)) = listener.accept().await {
      let mut stream = BufReader::new(stream);
      let mut bearer = String::new();
      let mut line = String::new();

      while stream.read_line(&mut line).await.unwrap() > 0 && line != "\r\n" {
        if let Some(value) = line.strip_prefix("Authorization: Bearer ") {
          bearer = value.trim().to_owned();
        }

        line.clear();
      }

      let status = if taken.contains(&bearer.as_str()) { "200 OK" } else { "403 Forbidden" };

      kept.lock().unwrap().push(bearer);

      let answer = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");

      stream.write_all(answer.as_bytes()).await.unwrap();
      stream.shutdown().await.unwrap();
    }
  });

  heard
}

// The testbed's key where one stands, the bearers the host takes, whether it answers up, and those it heard.
type Case = (Option<&'static str>, &'static [&'static str], bool, &'static [&'static str]);

#[tokio::test]
async fn the_health_probe_asks_under_the_testbeds_key_and_once_more_under_the_issuer_token() {
  let cases: [Case; 4] = [
    (Some("testbed-key"), &["testbed-key"], true, &["testbed-key"]),
    (Some("testbed-key"), &["issuer"], true, &["testbed-key", "issuer"]),
    (None, &["issuer"], true, &["issuer"]),
    (Some("testbed-key"), &[], false, &["testbed-key", "issuer"]),
  ];

  for (key, taken, up, expected) in cases {
    // A socket's path is held to about a hundred bytes, so it stands in a short folder.
    let folder = tempfile::Builder::new().prefix("hp").tempdir_in("/tmp").unwrap();
    let data = folder.path().join("data");

    std::fs::create_dir_all(data.join("env/identity")).unwrap();
    std::fs::create_dir_all(data.join("tool-host")).unwrap();
    std::fs::create_dir_all(folder.path().join("bmo")).unwrap();
    std::fs::write(data.join("tool-host/issuer-token"), "issuer\n").unwrap();

    if let Some(key) = key {
      std::fs::write(data.join("env/identity/testbed.token"), format!("{key}\n")).unwrap();
    }

    let heard = serve(&folder.path().join("bmo/mcp-host.sock"), taken);
    let status = Command::new("sh")
      .args(["-c", &health()])
      .env("BMO_DATA_DIR", &data)
      .env("XDG_RUNTIME_DIR", folder.path())
      .status()
      .await
      .unwrap();

    assert_eq!(status.success(), up, "{key:?} {taken:?}");
    assert_eq!(*heard.lock().unwrap(), expected, "{key:?} {taken:?}");
  }
}
