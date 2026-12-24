//! The hand-over a restart of the unit makes (docs/mcp-host.md, 「The host's stop」): a launcher asked to stop ends
//! while the host it ran still holds its calls, and the next launcher's host serves beside it.

use std::fs;
use std::path::PathBuf;

use bmo_pocket_client::transport::{Reply, request};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::calls::WAITER_MANIFEST;
use super::processes::{ask_to_stop, exited};
use super::{
  HOLDER_SCRIPT, Running, Scratch, control, end_of, issue, issued_ask, on_tools_face, place, record, until,
};

// The hosts the launchers of one test ran and the calls they hold, all let go and taken down with the test: a host
// outlives its launcher, and nothing else would end it.
struct Ran<'a> {
  scratch: &'a Scratch,
  hosts: Vec<u32>,
}

impl Ran<'_> {
  // A launcher and the pid of the host it runs.
  fn stand_on(&mut self, port: u16) -> (Running, u32) {
    let launcher = self.scratch.launch("stand", port, &[]);
    let pid = launcher.child.id();
    let children = fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap();
    let host = children.split_whitespace().next().expect("the launcher runs a host").parse().unwrap();

    self.hosts.push(host);
    (launcher, host)
  }
}

impl Drop for Ran<'_> {
  fn drop(&mut self) {
    for call in ["cut", "kept", "last"] {
      let _ = fs::write(self.file(call, "released"), "");
    }

    let data = self.scratch.data.path().to_string_lossy().into_owned();

    for pid in &self.hosts {
      let ours =
        fs::read_to_string(format!("/proc/{pid}/cmdline")).is_ok_and(|words| words.contains(&data));

      if ours {
        // SAFETY: a signal to a host a launcher of this test ran, its command line naming this test's data root.
        unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
      }
    }
  }
}

impl Ran<'_> {
  fn file(&self, call: &str, end: &str) -> PathBuf {
    self.scratch.data.path().join(format!("{call}.{end}"))
  }

  fn holding(&self, call: &str) -> Value {
    json!({
      "started": self.file(call, "started").to_string_lossy(),
      "released": self.file(call, "released").to_string_lossy(),
      "say": format!("{call} ended"),
    })
  }

  async fn started(&self, call: &str) {
    let started = self.file(call, "started");

    until("the call's start", || {
      let written = fs::read_to_string(&started).is_ok_and(|pid| !pid.is_empty());

      async move { written }
    })
    .await;
  }

  // A call a request waits on, through the control socket.
  async fn waited(&self, host: &Running, token: &str, call: &str) -> JoinHandle<Reply> {
    let asked = json!({ "namespace": "garden", "name": "wait", "input": self.holding(call) });
    let (socket, token) = (host.control.clone(), token.to_owned());
    let waiting = tokio::spawn(async move {
      request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
    });

    self.started(call).await;
    waiting
  }
}

// Whether the process has ended, one not yet reaped among the ended.
fn ended(pid: u32) -> bool {
  fs::read_to_string(format!("/proc/{pid}/stat"))
    .map_or(true, |stat| stat.rsplit_once(") ").is_some_and(|(_, state)| state.starts_with('Z')))
}

fn said(reply: &Reply) -> Value {
  reply.json().unwrap()["result"]["content"][0]["text"].clone()
}

async fn stood_down(launcher: &mut Running) {
  ask_to_stop(launcher);
  exited(launcher).await;
  assert!(launcher.child.try_wait().unwrap().is_some_and(|status| status.success()));
}

// "The host closes its own end once every listening socket is given up" (docs/mcp-host.md, 「The host's stop」): the
// launcher ends while its host holds a call of each kind, the next one serves on the same port, a cancel there ends
// that call alone, the other answers who asked it, and the stopped host ends by itself. A launcher killed outright
// stops its host the same way, its call answered to the end.
#[tokio::test]
async fn a_launcher_hands_over_while_its_host_ends_the_calls_it_holds() {
  let scratch = Scratch::new();

  place(
    &scratch.tools(),
    "waiter",
    &[
      ("tool.toml", WAITER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("holder.py", HOLDER_SCRIPT),
    ],
  );

  let mut ran = Ran {
    scratch: &scratch,
    hosts: Vec::new(),
  };
  let (mut first, first_host) = ran.stand_on(0);
  let token = issue(&first, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;
  let kept = ran.waited(&first, &token, "kept").await;
  let asked = json!({ "tool": "garden/wait", "arguments": ran.holding("cut") });
  let (status, cut) = on_tools_face(first.port, token.clone(), "/use", asked).await;

  assert_eq!(status, StatusCode::OK, "{cut}");
  ran.started("cut").await;
  stood_down(&mut first).await;

  let (mut second, _) = ran.stand_on(first.port);

  assert_eq!(second.port, first.port);

  let health = issued_ask(&second, Method::GET, "/health").await;

  assert_eq!(health["callsInHand"], 2, "{health}");

  let id = cut["id"].as_str().unwrap();
  let path = format!("/uses/{id}/cancel");
  let cancelled = control(&second, Method::POST, &path, Some(&second.issuer), None).await;

  assert_eq!(cancelled.status, StatusCode::OK);
  assert_eq!(end_of(&scratch, id).unwrap()["state"], "cancelled");
  assert!(!kept.is_finished() && !ended(first_host));
  fs::write(ran.file("kept", "released"), "").unwrap();
  assert_eq!(said(&kept.await.unwrap()), "kept ended");
  until("the first host's end", || async { ended(first_host) }).await;

  let last = ran.waited(&second, &token, "last").await;
  let second_host = ran.hosts[1];

  second.child.kill().unwrap();
  second.child.wait().unwrap();
  until("the second host to give its sockets up", || async { !second.control.exists() }).await;

  let (mut third, _) = ran.stand_on(first.port);

  assert!(!last.is_finished());
  fs::write(ran.file("last", "released"), "").unwrap();
  assert_eq!(said(&last.await.unwrap()), "last ended");
  until("the second host's end", || async { ended(second_host) }).await;

  // A host that dies with no stop asked of it takes its launcher down in failure, so the unit starts another.
  // SAFETY: a signal to the host the third launcher of this test runs, which still serves.
  assert_eq!(unsafe { libc::kill(ran.hosts[2] as i32, libc::SIGKILL) }, 0);
  exited(&mut third).await;
  assert!(third.child.try_wait().unwrap().is_some_and(|status| !status.success()));
}
