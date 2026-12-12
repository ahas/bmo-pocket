//! A request made under a unit's key, and once more under the old token where the host refuses the key.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};

use bmo_pocket_client::Pocket;
use http::{Method, StatusCode};

#[tokio::test]
async fn a_refused_key_is_followed_by_the_old_token_once_and_a_taken_one_is_not() {
  let folder = std::env::temp_dir().join(format!("pocket-client-{}", std::process::id()));
  std::fs::create_dir_all(&folder).unwrap();
  let socket = folder.join("host.sock");
  let _ = std::fs::remove_file(&socket);
  let listener = UnixListener::bind(&socket).unwrap();
  let heard = Arc::new(Mutex::new(Vec::<String>::new()));
  let seen = heard.clone();

  std::thread::spawn(move || {
    for stream in listener.incoming() {
      let mut stream = stream.unwrap();
      let mut bearer = String::new();

      for line in BufReader::new(stream.try_clone().unwrap()).lines() {
        let line = line.unwrap();

        if let Some(value) = line.to_ascii_lowercase().strip_prefix("authorization: bearer ") {
          bearer = value.to_owned();
        }
        if line.is_empty() {
          break;
        }
      }

      let status = if bearer == "refused-key" { "403 Forbidden" } else { "200 OK" };
      seen.lock().unwrap().push(bearer);
      write!(stream, "HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
    }
  });

  let asked = async |key: &str| {
    let pocket = Pocket::at(&socket, key).with_fallback(Some("issuer".to_owned()));

    pocket.ask(Method::GET, "/discipline", None).await.unwrap().status
  };

  assert_eq!(asked("refused-key").await, StatusCode::OK);
  assert_eq!(asked("taken-key").await, StatusCode::OK);
  assert_eq!(*heard.lock().unwrap(), ["refused-key", "issuer", "taken-key"]);
  std::fs::remove_dir_all(&folder).unwrap();
}
