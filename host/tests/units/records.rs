use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bmo_tool::{Kept, Session};
use mcp_host::records::{Records, TOKEN_PREFIX, kept_token, now_ms};
use serde_json::json;

// A value a record keeps — a browser, in the web tools — that notes being ended.
struct Browser(Arc<AtomicUsize>);

impl Kept for Browser {
  fn close(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(async {
      self.0.fetch_add(1, Ordering::SeqCst);
    })
  }
}

fn session(expires_at: Option<u64>) -> Session {
  serde_json::from_value(json!({
    "holderName": "reader",
    "namespaces": ["web"],
    "capabilities": ["web.read"],
    "grants": [],
    "expiresAt": expires_at,
    "createdAt": now_ms(),
  }))
  .unwrap()
}

// A record past its `expiresAt` loses what it keeps at the next sweep, and every one goes when the host stops.
#[tokio::test]
async fn a_record_past_its_expiry_is_dropped_at_the_next_sweep_and_its_kept_values_end() {
  let place = tempfile::tempdir().unwrap();
  let records = Records::load(place.path()).unwrap();
  let ended = Arc::new(AtomicUsize::new(0));
  let resident = records.issue(session(None)).unwrap();
  let run = records.issue(session(Some(now_ms() + 3_600_000))).unwrap();
  let lapsing = records.issue(session(Some(now_ms() + 50))).unwrap();

  for token in [&resident, &run, &lapsing] {
    records.get(token).unwrap().1.kept.get_or_keep(|| Browser(ended.clone()));
  }

  assert!(records.prune().is_empty());
  std::thread::sleep(std::time::Duration::from_millis(60));

  let gone = records.prune();

  assert_eq!(gone.len(), 1);

  for (_, session) in gone {
    session.kept.close().await;
  }

  assert_eq!(ended.load(Ordering::SeqCst), 1);
  assert!(records.get(&lapsing).is_none());
  assert!(records.get(&resident).is_some() && records.get(&run).is_some());
  // What the others keep lives in the host's own process, so it goes as the host stops: a browser is
  // started to die with the process that started it.
}

// The form the shared secret shapes' `sk-key` shape finds a run by: `sk-` and at least 20 of its letters after.
fn found_by_its_prefix(token: &str) -> bool {
  token.starts_with(TOKEN_PREFIX)
    && token.strip_prefix("sk-").is_some_and(|rest| {
      rest.len() >= 20
        && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    })
}

// The issuer token and the console token a first start makes, and every session's token, are minted under the
// prefix, so the secret shapes find each wherever it is written.
#[test]
fn every_token_the_host_mints_begins_with_its_prefix() {
  let place = tempfile::tempdir().unwrap();
  let made = kept_token(&place.path().join("tool-host/issuer-token")).unwrap();
  let records = Records::load(&place.path().join("sessions")).unwrap();
  let issued = records.issue(session(None)).unwrap();

  for token in [&made, &issued] {
    assert!(
      found_by_its_prefix(token),
      "a token of {} bytes is not minted under the prefix",
      token.len()
    );
  }

  assert!(records.get(&issued).is_some());
}

// A token file made before the prefix is read as it stands and never rewritten, so its token goes on working.
#[test]
fn a_token_made_before_the_prefix_is_read_as_it_stands() {
  let place = tempfile::tempdir().unwrap();
  let file = place.path().join("console-token");
  let bare = "0f".repeat(32);

  std::fs::write(&file, format!("{bare}\n")).unwrap();

  assert_eq!(kept_token(&file).unwrap(), bare);
  assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{bare}\n"));
}
