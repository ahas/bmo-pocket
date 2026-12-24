//! Asynchronous calls and their wakes (docs/api.md, 「Asynchronous calls」).

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bmo_pocket_client::transport::request;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

use super::processes::{ask_to_stop, exited, stopped_listening};
use super::{
  HOLDER_SCRIPT, Running, Scratch, alive, control, end_of, issue, issued_ask, on_tools_face, place, record,
  tools_face, until,
};

// A read on the tools face, likewise.
async fn read_on_tools_face(port: u16, token: &str, path: &str) -> (StatusCode, Value) {
  tools_face(port, token.to_owned(), Method::GET, path, String::new()).await
}

// A tool that waits until it is released, then says so, and holds nothing else.
pub(super) const WAITER_MANIFEST: &str = r#"
[tool]
name = "waiter"
protocol = 1
language = "python"
run = ["python3", "holder.py"]

[[entry]]
namespace = "garden"
name = "wait"
description = "Waits until it is released."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }
"#;

// How the stand-in receiver meets a wake: cuts each connection as it opens, holds it open and never answers, reads
// the wake and keeps it but cuts the connection before answering, queues it and answers its id, or queues
// it under its own token alone, any other bearer refused.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Meets {
  Cut,
  Silent,
  Swallowed,
  Queued,
  TokenAlone,
}

// The receiver standing in on a loopback port, meeting each wake as it is set to; every wake it read is kept, in
// order, and a queued one is answered with its place in that order.
struct Receiver {
  port: u16,
  meets: Arc<AtomicU8>,
  connections: Arc<AtomicUsize>,
  queued: Arc<Mutex<Vec<Value>>>,
  /// The bearer each wake read came under, in order.
  bearers: Arc<Mutex<Vec<String>>>,
  serving: tokio::task::JoinHandle<()>,
}

impl Drop for Receiver {
  fn drop(&mut self) {
    self.serving.abort();
  }
}

impl Receiver {
  async fn closed() -> Self {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let meets = Arc::new(AtomicU8::new(Meets::Cut as u8));
    let connections = Arc::new(AtomicUsize::new(0));
    let queued = Arc::new(Mutex::new(Vec::new()));
    let bearers = Arc::new(Mutex::new(Vec::new()));
    let (meeting, counted, kept, heard) =
      (meets.clone(), connections.clone(), queued.clone(), bearers.clone());
    let serving = tokio::spawn(async move {
      // The connections a silent receiver holds, which go with this task.
      let mut held = Vec::new();

      while let Ok((stream, _)) = listener.accept().await {
        counted.fetch_add(1, Ordering::SeqCst);

        match meeting.load(Ordering::SeqCst) {
          now if now == Meets::Cut as u8 => continue,
          now if now == Meets::Silent as u8 => {
            held.push(stream);
            continue;
          }
          _ => {}
        }

        let (kept, meeting, heard) = (kept.clone(), meeting.clone(), heard.clone());
        let answer = service_fn(move |asked: Request<Incoming>| {
          let (kept, meeting, heard) = (kept.clone(), meeting.clone(), heard.clone());

          async move {
            let bearer = asked
              .headers()
              .get(http::header::AUTHORIZATION)
              .and_then(|value| value.to_str().ok())
              .and_then(|value| value.strip_prefix("Bearer "))
              .unwrap_or_default()
              .to_owned();

            heard.lock().unwrap().push(bearer.clone());

            if meeting.load(Ordering::SeqCst) == Meets::TokenAlone as u8 && bearer != "receiver-token" {
              let refused = Full::new(Bytes::from(json!({ "code": "forbidden" }).to_string()));

              return Ok(http::Response::builder().status(StatusCode::FORBIDDEN).body(refused).unwrap());
            }

            let body = asked.into_body().collect().await.map_err(std::io::Error::other)?.to_bytes();
            let id = {
              let mut kept = kept.lock().unwrap();

              kept.push(serde_json::from_slice(&body).unwrap_or(Value::Null));
              kept.len()
            };

            if meeting.load(Ordering::SeqCst) == Meets::Swallowed as u8 {
              return Err(std::io::Error::other("the stand-in cut the connection before answering"));
            }

            let said = Full::new(Bytes::from(json!({ "id": id }).to_string()));

            Ok(http::Response::builder().status(StatusCode::CREATED).body(said).unwrap())
          }
        });

        tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), answer));
      }
    });

    Self {
      port,
      meets,
      connections,
      queued,
      bearers,
      serving,
    }
  }

  fn meet(&self, meets: Meets) {
    self.meets.store(meets as u8, Ordering::SeqCst);
  }

  fn open(&self) {
    self.meet(Meets::Queued);
  }

  fn queued(&self) -> Vec<Value> {
    self.queued.lock().unwrap().clone()
  }

  // Where the host reads the receiver from: the env file under its data root.
  fn publish(&self, scratch: &Scratch) {
    let env = scratch.data.path().join("env");

    fs::create_dir_all(&env).unwrap();
    fs::write(
      env.join("receiver.env"),
      format!("RECEIVER_ADDRESS=http://127.0.0.1:{}\nRECEIVER_TOKEN=receiver-token\n", self.port),
    )
    .unwrap();
  }
}

// The waiter placed before the host reads its tools, a session issued that holds it, and the waits an owed wake
// takes and the span of one try kept short.
async fn waiting_host(scratch: &Scratch) -> (Running, String) {
  place(
    &scratch.tools(),
    "waiter",
    &[
      ("tool.toml", WAITER_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("holder.py", HOLDER_SCRIPT),
    ],
  );

  let host = scratch.start_with(&["--wake-retry-ms", "20", "--wake-try-ms", "200"]);
  let token = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;

  (host, token)
}

// An asynchronous call of the waiter, answered with the call's id; released at once where `release` says so.
async fn wait_call(scratch: &Scratch, host: &Running, token: &str, call: &str, release: bool) -> String {
  let root = scratch.data.path();
  let released = root.join(format!("{call}.released"));

  if release {
    fs::write(&released, "").unwrap();
  }

  let arguments = json!({
    "started": root.join(format!("{call}.started")).to_string_lossy(),
    "released": released.to_string_lossy(),
    "say": format!("{call} ended"),
  });
  let asked = json!({
    "tool": "garden/wait",
    "arguments": arguments,
    "memory": "what it was waiting for",
    "room": 42,
    "agent": "tester",
  });
  let (status, kept) = on_tools_face(host.port, token.to_owned(), "/use", asked).await;

  assert_eq!(status, StatusCode::OK, "{kept}");
  kept["id"].as_str().unwrap().to_owned()
}

// The wake the receiver queued for the call `id`, where it queued one.
fn fact_for(receiver: &Receiver, id: &str) -> Option<Value> {
  receiver.queued().into_iter().find(|asked| asked["said"]["fact"]["use"] == id)
}

// "A wake that could not be queued is retried until queued" (docs/api.md, 「Asynchronous calls」): the receiver cuts
// every connection, the end says the wake is owed and why after more than one try, and once the receiver opens the
// same host queues it, once.
#[tokio::test]
async fn a_wake_the_receiver_cuts_is_owed_and_asked_again_until_it_is_queued() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.publish(&scratch);

  let (host, token) = waiting_host(&scratch).await;
  let id = wait_call(&scratch, &host, &token, "quick", true).await;

  until("the wake owed after two tries", || {
    let end = end_of(&scratch, &id);

    async move {
      end.is_some_and(|end| end["wake"]["pending"] == true && end["wake"]["tries"].as_u64() >= Some(2))
    }
  })
  .await;

  let owed = end_of(&scratch, &id).unwrap();

  assert_eq!(owed["state"], "done");
  assert!(owed["wake"]["error"].as_str().unwrap().contains("out of reach"), "{owed}");
  assert!(receiver.queued().is_empty());

  receiver.open();

  until("the wake queued", || {
    let end = end_of(&scratch, &id);

    async move { end.is_some_and(|end| end["wake"].get("id").is_some()) }
  })
  .await;

  let queued = receiver.queued();
  let fact = &queued[0]["said"]["fact"];

  assert_eq!(queued.len(), 1);
  assert_eq!(
    (&queued[0]["agentName"], &queued[0]["room"], &queued[0]["sort"]),
    (&json!("tester"), &json!(42), &json!("use-ended"))
  );
  assert_eq!(fact["memory"], "what it was waiting for");
  assert_eq!(end_of(&scratch, &id).unwrap()["wake"], json!({ "id": 1 }));
  assert_eq!((fact["use"].as_str(), fact["state"].as_str()), (Some(id.as_str()), Some("done")));
  assert!(receiver.connections.load(Ordering::SeqCst) > 2);
  assert!(scratch.log().contains("failed its try 2"), "{}", scratch.log());
}

// "A call is read back by the session that asked it alone" (docs/api.md, 「Asynchronous calls」): another session
// finds neither the call nor a list holding it, and a call of a tool the session does not reach keeps nothing.
#[tokio::test]
async fn a_call_is_read_back_by_its_own_session_alone_and_an_unknown_tool_keeps_none() {
  let scratch = Scratch::new();
  let (host, token) = waiting_host(&scratch).await;
  let other = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;
  let unknown = json!({ "tool": "garden/nope", "arguments": {} });
  let (status, refused) = on_tools_face(host.port, token.clone(), "/use", unknown).await;

  assert_eq!(status, StatusCode::NOT_FOUND, "{refused}");
  assert!(refused["error"].as_str().unwrap().contains("garden/nope"), "{refused}");
  assert_eq!(fs::read_dir(scratch.data.path().join("use")).map_or(0, Iterator::count), 0);

  let id = wait_call(&scratch, &host, &token, "quick", true).await;
  let one = format!("/use/{id}");
  let (status, refused) = read_on_tools_face(host.port, &other, &one).await;

  assert_eq!((status, &refused["code"]), (StatusCode::NOT_FOUND, &json!("not-found")));
  assert_eq!(read_on_tools_face(host.port, &other, "/use").await.1["items"], json!([]));
  assert_eq!(read_on_tools_face(host.port, &token, &one).await.0, StatusCode::OK);

  let (_, page) = read_on_tools_face(host.port, &token, "/use").await;

  assert_eq!(page["items"].as_array().unwrap().len(), 1, "{page}");
  assert_eq!(page["items"][0]["id"], json!(id));
}

// "The wake goes under the host's key, and once more under the receiver's token where the receiver refuses
// the key" (docs/api.md, 「Asynchronous calls」).
#[tokio::test]
async fn a_wake_goes_under_the_hosts_key_and_once_more_under_the_token_where_the_key_is_refused() {
  for (meets, expected) in [
    (Meets::Queued, vec!["pocket-key"]),
    (Meets::TokenAlone, vec!["pocket-key", "receiver-token"]),
  ] {
    let scratch = Scratch::new();
    let receiver = Receiver::closed().await;
    let identity = scratch.data.path().join("env/identity");

    receiver.publish(&scratch);
    receiver.meet(meets);
    fs::create_dir_all(&identity).unwrap();
    fs::write(identity.join("pocket.token"), "pocket-key\n").unwrap();

    let (host, token) = waiting_host(&scratch).await;
    let id = wait_call(&scratch, &host, &token, "quick", true).await;

    until("the wake queued", || {
      let end = end_of(&scratch, &id);

      async move { end.is_some_and(|end| end["wake"].get("id").is_some()) }
    })
    .await;

    assert_eq!(*receiver.bearers.lock().unwrap(), expected);
    assert_eq!(receiver.queued().len(), 1);
  }
}

// "`POST /uses/{id}/cancel` is the issuer's cancel of one call still running" (docs/api.md, 「Asynchronous calls」):
// a waiting call is ended where it stands, kept `cancelled` with the reason, and its agent woken with it; a cancel of
// a call that ended leaves it as it stands, and an id the host keeps no call of is not found.
#[tokio::test]
async fn the_issuer_cancels_a_running_call_and_its_wake_says_so() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.publish(&scratch);
  receiver.open();

  let (host, token) = waiting_host(&scratch).await;
  let id = wait_call(&scratch, &host, &token, "held", false).await;
  let started = scratch.data.path().join("held.started");

  until("the held call's start", || {
    let started = started.clone();

    async move { fs::read_to_string(&started).is_ok_and(|pid| !pid.is_empty()) }
  })
  .await;

  let pid = fs::read_to_string(&started).unwrap();
  let path = format!("/uses/{id}/cancel");
  let asked = json!({ "reason": "let go from the console" });
  let refused = control(&host, Method::POST, &path, Some(&token), Some(&asked)).await;

  assert_eq!(refused.status, StatusCode::FORBIDDEN, "a session's token cancels nothing");

  let cancelled = control(&host, Method::POST, &path, Some(&host.issuer), Some(&asked)).await;
  let call = cancelled.json().unwrap();

  assert_eq!(cancelled.status, StatusCode::OK, "{call}");
  assert_eq!(call["state"], "cancelled", "{call}");
  assert_eq!(
    call["summary"], "garden/wait was cancelled by the issuer: let go from the console",
    "{call}"
  );

  until("the held call's process to end", || {
    let pid = pid.clone();

    async move { !alive(&pid) }
  })
  .await;

  until("the cancel's wake", || {
    let fact = fact_for(&receiver, &id);

    async move { fact.is_some() }
  })
  .await;

  assert_eq!(fact_for(&receiver, &id).unwrap()["said"]["fact"]["state"], "cancelled");

  let again = control(&host, Method::POST, &path, Some(&host.issuer), None).await;

  assert_eq!(again.status, StatusCode::OK);
  assert_eq!(again.json().unwrap()["summary"], call["summary"], "an ended call is left as it stands");

  let unknown =
    control(&host, Method::POST, "/uses/garden-wait-none/cancel", Some(&host.issuer), None).await;

  assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

// "At its start the host settles every record it keeps" (docs/api.md, 「Asynchronous calls」): a host killed with one
// call's wake owed and another call running leaves both told by the host started after it, the second ended `lost`.
#[tokio::test]
async fn the_host_started_after_one_killed_mid_work_queues_its_owed_wake_and_tells_its_lost_call() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.publish(&scratch);

  let (mut first, token) = waiting_host(&scratch).await;
  let owed = wait_call(&scratch, &first, &token, "owed", true).await;
  let running = wait_call(&scratch, &first, &token, "running", false).await;
  let started = scratch.data.path().join("running.started");

  until("the first wake owed and the second call under way", || {
    let end = end_of(&scratch, &owed);
    let started = fs::read_to_string(&started).unwrap_or_default();

    async move { end.is_some_and(|end| end["wake"]["pending"] == true) && !started.is_empty() }
  })
  .await;

  first.child.kill().unwrap();
  first.child.wait().unwrap();

  // The waiter outlives its host; it is taken down here, as nothing else would.
  let pid: i32 = fs::read_to_string(&started).unwrap().trim().parse().unwrap();

  // SAFETY: the pid the waiter this test started wrote of itself, whose host is gone and never waited on it.
  unsafe { libc::kill(pid, libc::SIGKILL) };
  assert!(end_of(&scratch, &running).is_none());
  assert!(receiver.queued().is_empty());

  receiver.open();

  let _second = scratch.start_with(&["--wake-retry-ms", "20"]);

  until("both wakes queued", || {
    let ends = [end_of(&scratch, &owed), end_of(&scratch, &running)];

    async move { ends.iter().all(|end| end.as_ref().is_some_and(|end| end["wake"].get("id").is_some())) }
  })
  .await;

  let lost = end_of(&scratch, &running).unwrap();
  let told_lost = fact_for(&receiver, &running).unwrap();
  let told_owed = fact_for(&receiver, &owed).unwrap();

  assert_eq!(receiver.queued().len(), 2);
  assert_eq!(lost["state"], "lost");
  assert!(lost["summary"].as_str().unwrap().contains("was lost"), "{lost}");
  assert_eq!(told_lost["said"]["fact"]["state"], "lost");
  assert_eq!(told_lost["said"]["fact"]["summary"], lost["summary"]);
  assert_eq!(told_owed["said"]["fact"]["state"], "done");
  assert_eq!(told_owed["said"]["fact"]["summary"], "garden/wait answered: owed ended");
}

// "A connection cut and a try left unanswered ... all alike" and "the receiver may queue it twice; it is never left
// untold" (docs/api.md, 「Asynchronous calls」): a receiver that holds the connection and never answers leaves the
// wake owed once the try's span has passed; one that reads the wake and cuts the connection before answering is
// asked again, so it reads the same wake more than once; and once it answers, the end names the last of them.
#[tokio::test]
async fn a_wake_never_answered_or_cut_once_read_is_asked_again_until_it_is_answered() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.meet(Meets::Silent);
  receiver.publish(&scratch);

  let (host, token) = waiting_host(&scratch).await;
  let id = wait_call(&scratch, &host, &token, "quick", true).await;
  let failed_by = |words: &'static str| {
    let end = end_of(&scratch, &id);

    async move { end.is_some_and(|end| end["wake"]["error"].as_str().is_some_and(|why| why.contains(words))) }
  };

  until("a try left unanswered", || failed_by("did not answer within 200 ms")).await;
  assert!(receiver.queued().is_empty());

  receiver.meet(Meets::Swallowed);

  until("a try read and cut", || failed_by("out of reach")).await;
  assert!(!receiver.queued().is_empty());

  receiver.open();

  until("the wake queued", || {
    let end = end_of(&scratch, &id);

    async move { end.is_some_and(|end| end["wake"].get("id").is_some()) }
  })
  .await;

  let read = receiver.queued();

  assert!(read.len() >= 2, "{read:?}");
  assert!(read.iter().all(|asked| asked["said"]["fact"]["use"] == id.as_str()), "{read:?}");
  assert_eq!(end_of(&scratch, &id).unwrap()["wake"], json!({ "id": read.len() }));
}

// "A stop leaves an owed wake on disk for the host started next" (docs/api.md, 「Asynchronous calls」): a host asked by
// `SIGTERM` to stop while a wake is owed exits without waiting on it, and the host started after it queues the wake.
#[tokio::test]
async fn a_host_stopped_with_a_wake_owed_exits_and_the_host_started_next_queues_it() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.publish(&scratch);

  let (mut first, token) = waiting_host(&scratch).await;
  let id = wait_call(&scratch, &first, &token, "owed", true).await;

  until("the wake owed", || {
    let end = end_of(&scratch, &id);

    async move {
      end.is_some_and(|end| end["wake"]["pending"] == true && end["wake"]["tries"].as_u64() >= Some(1))
    }
  })
  .await;

  // SAFETY: a signal to the host this test started, which has not been waited for, so its pid is its own.
  assert_eq!(unsafe { libc::kill(first.child.id() as i32, libc::SIGTERM) }, 0);

  let mut exited = None;

  until("the stopped host's exit", || {
    exited = first.child.try_wait().unwrap();

    let done = exited.is_some();

    async move { done }
  })
  .await;

  assert!(exited.unwrap().success());
  assert_eq!(end_of(&scratch, &id).unwrap()["wake"]["pending"], true);
  assert!(receiver.queued().is_empty());

  receiver.open();

  let _second = scratch.start_with(&["--wake-retry-ms", "20"]);

  until("the wake queued", || {
    let end = end_of(&scratch, &id);

    async move { end.is_some_and(|end| end["wake"].get("id").is_some()) }
  })
  .await;

  let queued = receiver.queued();

  assert_eq!(queued.len(), 1);
  assert_eq!(queued[0]["said"]["fact"]["use"], id.as_str());
  assert_eq!(queued[0]["said"]["fact"]["state"], "done");
  assert_eq!(end_of(&scratch, &id).unwrap()["wake"], json!({ "id": 1 }));
}

// Two entries the host's stop does not wait on, one declaring a second call does what the first did and one not.
const RESUMED_MANIFEST: &str = r#"
[tool]
name = "waiter"
protocol = 1
language = "python"
run = ["python3", "waiter.py"]

[[entry]]
namespace = "garden"
name = "wait"
description = "Waits until it is released."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true, idempotent = true }
ends_at_stop = true

[[entry]]
namespace = "garden"
name = "linger"
description = "Waits until it is released, once."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }
ends_at_stop = true

[[entry]]
namespace = "garden"
name = "stay"
description = "Waits until it is released, holding the stop."
input = "any.json"
capabilities = ["garden.read"]
hints = { read_only = true }
"#;

// Keeps what each run was told of the first asking, a line each, then its pid, and answers once released.
const RESUMED_SCRIPT: &str = r#"
import json, os, sys, time

handed = json.load(sys.stdin)
given = handed["arguments"]
open(given["started"] + ".told", "a").write(json.dumps(handed.get("first_asked_at")) + "\n")
open(given["started"], "w").write(str(os.getpid()))

while not os.path.exists(given["released"]):
    time.sleep(0.01)

print(json.dumps({"content": [{"type": "text", "text": "released"}], "isError": False}))
"#;

// A host holding the two entries, the receiver queuing, and a session that holds them.
async fn resumable_host(scratch: &Scratch, receiver: &Receiver) -> (Running, String) {
  receiver.publish(scratch);
  receiver.open();
  place(
    &scratch.tools(),
    "waiter",
    &[
      ("tool.toml", RESUMED_MANIFEST),
      ("any.json", r#"{ "type": "object" }"#),
      ("waiter.py", RESUMED_SCRIPT),
    ],
  );

  let host = scratch.start();
  let token = issue(&host, &record(&["garden.read"], json!({ "namespaces": ["garden"] }))).await;

  (host, token)
}

// A call of `tool` started and waiting: its id and the pid of its run.
async fn held_call(scratch: &Scratch, host: &Running, token: &str, tool: &str) -> (String, String) {
  let name = tool.replace('/', "-");
  let started = scratch.data.path().join(format!("{name}.started"));
  let arguments = json!({
    "started": started.to_string_lossy(),
    "released": scratch.data.path().join("released").to_string_lossy(),
  });
  let asked = json!({ "tool": tool, "arguments": arguments, "room": 42, "agent": "tester" });
  let (status, kept) = on_tools_face(host.port, token.to_owned(), "/use", asked).await;

  assert_eq!(status, StatusCode::OK, "{kept}");

  (kept["id"].as_str().unwrap().to_owned(), written(&started).await)
}

async fn written(file: &std::path::Path) -> String {
  until("the file written", || {
    let written = fs::read_to_string(file).is_ok_and(|text| !text.is_empty());

    async move { written }
  })
  .await;

  fs::read_to_string(file).unwrap()
}

// The host ended by `signal` and waited for.
async fn end_host(host: &mut Running, signal: i32) {
  // SAFETY: a signal to the host this test started, which has not been waited for, so its pid is its own.
  assert_eq!(unsafe { libc::kill(host.child.id() as i32, signal) }, 0);

  until("the host's exit", || {
    let exited = host.child.try_wait().unwrap().is_some();

    async move { exited }
  })
  .await;
}

async fn woken(receiver: &Receiver, id: &str) -> Value {
  until("the call's wake", || {
    let fact = fact_for(receiver, id);

    async move { fact.is_some() }
  })
  .await;

  fact_for(receiver, id).unwrap()["said"]["fact"].clone()
}

// "A call that may be taken up again" (docs/api.md, 「Asynchronous calls」): after a stop and after a kill alike it
// is running under the next host, told when it was first asked, and wakes its caller once with its own answer.
#[tokio::test]
async fn a_call_that_may_be_taken_up_runs_on_under_the_next_host_and_wakes_once() {
  for signal in [libc::SIGTERM, libc::SIGKILL] {
    let scratch = Scratch::new();
    let receiver = Receiver::closed().await;
    let (mut first, token) = resumable_host(&scratch, &receiver).await;
    let (id, pid) = held_call(&scratch, &first, &token, "garden/wait").await;
    let started = scratch.data.path().join("garden-wait.started");

    end_host(&mut first, signal).await;

    if signal == libc::SIGKILL {
      // SAFETY: the pid the run this test started wrote of itself, whose host is gone and never waited on it.
      unsafe { libc::kill(pid.parse().unwrap(), libc::SIGKILL) };
    }

    assert!(end_of(&scratch, &id).is_none());
    assert!(receiver.queued().is_empty());
    fs::remove_file(&started).unwrap();

    let second = scratch.start();

    written(&started).await;

    let (_, call) = read_on_tools_face(second.port, &token, &format!("/use/{id}")).await;

    assert_eq!(call["state"], "running", "{call}");

    fs::write(scratch.data.path().join("released"), "").unwrap();

    assert_eq!(woken(&receiver, &id).await["state"], "done");
    assert_eq!(receiver.queued().len(), 1);

    let told = fs::read_to_string(scratch.data.path().join("garden-wait.started.told")).unwrap();

    assert_eq!(told, format!("null\n{}\n", call["startedAt"]));
  }
}

// An entry that does not declare a second call harmless is refused at the stop as before; a call whose record
// lapsed while no host stood is kept `cancelled`.
#[tokio::test]
async fn a_stop_refuses_a_call_that_may_not_be_taken_up_and_a_lapsed_record_cancels_one_that_may() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;
  let (mut first, token) = resumable_host(&scratch, &receiver).await;
  let (once, _) = held_call(&scratch, &first, &token, "garden/linger").await;
  let (again, _) = held_call(&scratch, &first, &token, "garden/wait").await;

  end_host(&mut first, libc::SIGTERM).await;
  assert_eq!(end_of(&scratch, &once).unwrap()["state"], "refused");
  assert!(end_of(&scratch, &again).is_none());

  for file in fs::read_dir(scratch.data.path().join("tool-host/sessions")).unwrap() {
    let file = file.unwrap().path();
    let mut session: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();

    session["expiresAt"] = json!(1);
    fs::write(&file, session.to_string()).unwrap();
  }

  let _second = scratch.start();

  assert_eq!(woken(&receiver, &once).await["state"], "refused");

  let cancelled = woken(&receiver, &again).await;

  assert_eq!(cancelled["state"], "cancelled");
  assert_eq!(cancelled["summary"], "garden/wait was cancelled: its caller is gone");
}

// "The issuer cancels one call in hand by its id" (docs/mcp-host.md, 「The host's stop」): a call a request waits on,
// by the route, and an asynchronous one, by `bmo-pocket cancel`, each fail their caller alone; the call beside them
// answers as it is released.
#[tokio::test]
async fn one_call_in_hand_is_cancelled_by_its_id_and_the_others_answer() {
  let scratch = Scratch::new();
  let (host, token) = waiting_host(&scratch).await;
  let root = scratch.data.path().to_path_buf();
  let file = |call: &str, end: &str| root.join(format!("{call}.{end}"));
  let controlled = |call: &str| {
    let input = json!({
      "started": file(call, "started").to_string_lossy(),
      "released": file(call, "released").to_string_lossy(),
      "say": format!("{call} ended"),
    });
    let asked = json!({ "namespace": "garden", "name": "wait", "input": input });
    let (socket, token) = (host.control.clone(), token.clone());

    tokio::spawn(async move {
      request(&socket, Method::POST, "/tool-calls", Some(&token), Some(&asked)).await.unwrap()
    })
  };

  // Started one at a time, so the order `inHand` names them in says which is which.
  let cut = controlled("cut");
  written(&file("cut", "started")).await;
  let bystander = controlled("bystander");
  written(&file("bystander", "started")).await;
  let kept = wait_call(&scratch, &host, &token, "kept", false).await;
  let kept_pid = written(&file("kept", "started")).await;

  let health = issued_ask(&host, Method::GET, "/health").await;
  let id = |at: usize| health["inHand"][at]["id"].as_str().unwrap().to_owned();
  let path = format!("/calls/{}/cancel", id(0));
  let refused = control(&host, Method::POST, &path, Some(&token), None).await;

  assert_eq!(refused.status, StatusCode::FORBIDDEN, "a session's token cancels nothing");

  let asked = json!({ "reason": "it answers no more" });
  let ended = control(&host, Method::POST, &path, Some(&host.issuer), Some(&asked)).await;

  assert_eq!(ended.status, StatusCode::OK);
  assert_eq!(ended.json().unwrap()["id"], id(0).as_str());

  let answer = cut.await.unwrap();
  let said = String::from_utf8_lossy(&answer.body).into_owned();

  assert_eq!(answer.status, StatusCode::BAD_GATEWAY, "{said}");
  assert!(said.contains("garden/wait was cancelled by the issuer: it answers no more"), "{said}");

  let again = control(&host, Method::POST, &path, Some(&host.issuer), None).await;

  assert_eq!(again.status, StatusCode::NOT_FOUND);

  let by_command = Command::new(env!("CARGO_BIN_EXE_bmo-pocket"))
    .arg("--data-root")
    .arg(scratch.data.path())
    .args(["cancel", &id(2)])
    .env("BMO_MCP_HOST_SOCKET", &host.control)
    .output()
    .unwrap();

  assert!(by_command.status.success(), "{}", String::from_utf8_lossy(&by_command.stderr));

  until("the cancelled calls' processes to end", || {
    let pids = [fs::read_to_string(file("cut", "started")).unwrap(), kept_pid.clone()];

    async move { !pids.iter().any(|pid| alive(pid)) }
  })
  .await;

  until("the kept call's end", || {
    let ended = end_of(&scratch, &kept).is_some();

    async move { ended }
  })
  .await;

  let end = end_of(&scratch, &kept).unwrap();

  assert_eq!(end["state"], "cancelled", "{end}");
  assert_eq!(end["summary"], "garden/wait was cancelled by the issuer", "{end}");

  fs::write(file("bystander", "released"), "").unwrap();

  let answer = bystander.await.unwrap().json().unwrap();

  assert_eq!(answer["result"]["content"][0]["text"], "bystander ended");
}

// "a stopping host tries an owed wake no more once it has failed" and "A cancel of a call a stopped host owns is
// asked of that host" (docs/api.md, 「Asynchronous calls」): beside a first host still holding a call, one that ended
// in it with the receiver down is told once by the second and never lost, and a cancel asked of the second ends the
// one still running in the first.
#[tokio::test]
async fn a_stopping_hosts_calls_are_told_once_and_cancelled_through_the_serving_one() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;

  receiver.publish(&scratch);

  let (mut first, token) = waiting_host(&scratch).await;
  let ended = wait_call(&scratch, &first, &token, "ended", false).await;
  let held = wait_call(&scratch, &first, &token, "held", false).await;
  let file = |end: &str| scratch.data.path().join(end);

  written(&file("ended.started")).await;

  let pid = written(&file("held.started")).await;

  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let second = scratch.start_with(&["--wake-retry-ms", "20", "--wake-try-ms", "200"]);
  let read = format!("/use/{ended}");
  let (_, call) = read_on_tools_face(second.port, &token, &read).await;

  assert_eq!(call["state"], "running", "{call}");
  assert!(call.get("host").is_none(), "{call}");
  fs::write(file("ended.released"), "").unwrap();

  // Asked again after the one try of the first host, so the second holds the wake.
  until("the wake taken over", || {
    let end = end_of(&scratch, &ended);

    async move { end.is_some_and(|end| end["wake"]["tries"].as_u64() >= Some(3)) }
  })
  .await;
  receiver.open();
  assert_eq!(woken(&receiver, &ended).await["state"], "done");
  assert!(first.child.try_wait().unwrap().is_none());

  let path = format!("/uses/{held}/cancel");
  let cancelled = control(&second, Method::POST, &path, Some(&second.issuer), None).await;
  let call = cancelled.json().unwrap();

  assert_eq!((cancelled.status, &call["state"]), (StatusCode::OK, &json!("cancelled")), "{call}");
  until("the held call's process to end", || {
    let pid = pid.clone();

    async move { !alive(&pid) }
  })
  .await;
  assert_eq!(woken(&receiver, &held).await["state"], "cancelled");
  exited(&mut first).await;
  assert_eq!(receiver.queued().len(), 2);
}

// "A call that may be taken up again" (docs/api.md, 「Asynchronous calls」): the serving host takes it up while the
// stopped one still holds another call.
#[tokio::test]
async fn a_call_let_go_is_taken_up_while_the_stopped_host_still_holds_another() {
  let scratch = Scratch::new();
  let receiver = Receiver::closed().await;
  let (mut first, token) = resumable_host(&scratch, &receiver).await;
  let released = scratch.data.path().join("stay.released");
  let arguments = json!({
    "started": scratch.data.path().join("stay.started").to_string_lossy(),
    "released": released.to_string_lossy(),
  });
  let asked = json!({ "tool": "garden/stay", "arguments": arguments });
  let (status, stay) = on_tools_face(first.port, token.clone(), "/use", asked).await;

  assert_eq!(status, StatusCode::OK, "{stay}");
  written(&scratch.data.path().join("stay.started")).await;

  let (id, _) = held_call(&scratch, &first, &token, "garden/wait").await;
  let started = scratch.data.path().join("garden-wait.started");
  let before = written(&started).await;

  ask_to_stop(&first);
  until("the first host to stop listening", || stopped_listening(&first)).await;

  let second = scratch.start();

  until("the call taken up", || {
    let now = fs::read_to_string(&started).unwrap_or_default();
    let taken = !now.is_empty() && now != before;

    async move { taken }
  })
  .await;
  assert!(first.child.try_wait().unwrap().is_none());
  fs::write(scratch.data.path().join("released"), "").unwrap();
  assert_eq!(woken(&receiver, &id).await["state"], "done");
  fs::write(&released, "").unwrap();
  exited(&mut first).await;

  let stay = format!("/use/{}", stay["id"].as_str().unwrap());

  until("the other call's end", || async {
    read_on_tools_face(second.port, &token, &stay).await.1["state"] == "done"
  })
  .await;
}
