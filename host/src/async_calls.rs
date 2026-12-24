//! Asynchronous calls (`docs/api.md`, 「Asynchronous calls」): a session's call kept and run by the host itself,
//! its answer kept when it comes, and the caller's agent woken through the receiver. A caller's shell asks here
//! and writes nothing: the record, the timer and the wake stand with the service. A wake is owed until the receiver
//! queues it: kept as pending in the call's end, asked again with a growing wait, and asked again by the host
//! started next where a stop came first. Each record names one owner among the hosts sharing the data root: the one
//! serving leaves what a stopped one still holds, and takes it over once that host lets it go or ends.

use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher as _, RandomState};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use bmo_tool::Session;
use hyper::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::drain::{Held, cancelled_by_issuer};
use crate::error::HostError;
use crate::files;
use crate::handler::{Host, Refusal};
use crate::outbound::{Call, exchange};
use crate::records::{Records, now_ms};

/// The folder the calls stand under, inside the data root.
pub const FOLDER: &str = "use";
/// The file a call's request is kept in.
pub const REQUEST: &str = "request.json";
/// The file a call's answer is kept in.
pub const ANSWER: &str = "answer.json";
/// The file a call's end is kept in.
pub const END: &str = "end.json";

/// The sort every wake is queued under.
pub const SORT: &str = "use-ended";

// The longest summary a wake carries, in characters.
const SUMMARY_CHARS: usize = 160;

// How often the serving host looks at the records a stopped one still owns.
const FOLLOW: Duration = Duration::from_secs(1);

// The longest wait between two tries of an owed wake.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// How an owed wake is tried: the first wait before it is asked again, which doubles to a minute, and how long one
/// try waits on the receiver before it counts as failed.
#[derive(Debug, Clone, Copy)]
pub struct WakeTries {
  pub first_wait: Duration,
  pub span: Duration,
}

impl Default for WakeTries {
  fn default() -> Self {
    Self {
      first_wait: Duration::from_secs(1),
      span: Duration::from_secs(30),
    }
  }
}

/// A call as the caller asked it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
  /// The tool's full name, `<namespace>/<name>`.
  pub tool: String,
  /// The tool's own arguments.
  #[serde(default)]
  pub arguments: Map<String, Value>,
  /// What to hand back with the answer when it comes.
  #[serde(default)]
  pub memory: Option<String>,
  /// The room the wake is for, else the receiver's own choice.
  #[serde(default)]
  pub room: Option<i64>,
  /// The agent the wake is for.
  #[serde(default)]
  pub agent: Option<String>,
  /// The road the caller's turn was read on.
  #[serde(default)]
  pub via: Option<String>,
}

/// A call as it was asked, kept before it runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
  pub id: String,
  /// The session the call was asked under, by the record the token names: the same session alone reads it back.
  pub session: String,
  pub tool: String,
  pub reached_by: String,
  pub arguments: Map<String, Value>,
  pub memory: Option<String>,
  pub room: Option<i64>,
  pub agent: Option<String>,
  pub via: Option<String>,
  pub started_at: i64,
  /// The instance of the host that runs the call or owes its wake; none where a stopping one let it go.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub host: Option<String>,
}

/// How a call ended, and whether its wake was queued.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct End {
  pub ended_at: i64,
  pub state: String,
  pub summary: String,
  pub wake: Wake,
}

/// A call's wake: queued by the receiver under an instruction's id, or still owed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Wake {
  /// The receiver queued it as this instruction.
  Queued { id: i64 },
  /// Not queued yet: how many tries failed, and why the last one did.
  Owed {
    #[serde(default = "owed")]
    pending: bool,
    #[serde(default)]
    tries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
  },
}

impl Wake {
  /// A wake owed and not asked yet.
  pub fn fresh() -> Self {
    Self::Owed {
      pending: true,
      tries: 0,
      error: None,
    }
  }

  fn tries(&self) -> u32 {
    match self {
      Self::Queued { .. } => 0,
      Self::Owed { tries, .. } => *tries,
    }
  }
}

/// What cancels one running call: the cancel handed to its run.
type Canceller = tokio::sync::oneshot::Sender<Cancel>;

/// The cancel a run waits for.
type Cancelled = tokio::sync::oneshot::Receiver<Cancel>;

/// What a run came to: the tool's answer or the host's refusal, or none where its session no longer holds the tool.
type Ran = Option<Result<Value, Refusal>>;

/// A cancel as its run receives it: why, in the sentence its summary keeps, and who to tell once its end is kept.
struct Cancel {
  why: String,
  told: tokio::sync::oneshot::Sender<()>,
}

fn owed() -> bool {
  true
}

/// The calls the host keeps for its sessions: the data root they are kept under, each running call's canceller by
/// id, and how an owed wake is tried.
pub struct AsyncCalls {
  data_root: PathBuf,
  running: Mutex<HashMap<String, Option<Canceller>>>,
  /// The calls a stopped host still owns, followed until this one takes them over or they need nothing more.
  theirs: Mutex<BTreeSet<String>>,
  tries: WakeTries,
}

impl AsyncCalls {
  /// The calls kept under `data_root`, none running yet, an owed wake tried as `tries` says.
  pub fn new(data_root: PathBuf, tries: WakeTries) -> Self {
    Self {
      data_root,
      running: Mutex::new(HashMap::new()),
      theirs: Mutex::default(),
      tries,
    }
  }

  /// Every record kept settled before the host serves. One whose owner still stands is followed every second until
  /// that host lets it go or ends; any other is taken over at once.
  pub fn settle(self: &Arc<Self>, host: &Arc<Host>, records: &Arc<Records>) {
    let ids: Vec<String> = std::fs::read_dir(self.folder())
      .into_iter()
      .flatten()
      .filter_map(Result::ok)
      .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
      .filter(|id| readable(id))
      .collect();

    let followed = {
      let mut theirs = self.theirs();

      theirs.extend(ids.into_iter().filter(|id| !self.take_over(host, records, id)));
      !theirs.is_empty()
    };

    if followed {
      tokio::spawn(Arc::clone(self).follow(Arc::clone(host), Arc::clone(records)));
    }
  }

  fn theirs(&self) -> MutexGuard<'_, BTreeSet<String>> {
    self.theirs.lock().expect("the followed calls are held")
  }

  // The followed records looked at until each is taken over, or this host stops and leaves them to the next.
  async fn follow(self: Arc<Self>, host: Arc<Host>, records: Arc<Records>) {
    loop {
      tokio::select! {
        () = host.drain.stopping() => return,
        () = tokio::time::sleep(FOLLOW) => {}
      }

      let mut theirs = self.theirs();

      theirs.retain(|id| !self.take_over(&host, &records, id));

      if theirs.is_empty() {
        return;
      }
    }
  }

  // The record of `id` made this host's and done with: its run taken up or ended where it has no end, its wake asked
  // where one is owed. False where its owner still stands and may yet have something to do with it.
  fn take_over(self: &Arc<Self>, host: &Arc<Host>, records: &Records, id: &str) -> bool {
    let place = self.place(id);
    let Some(mut request) = read::<Kept>(&place.join(REQUEST)) else {
      return true;
    };

    if request.host.as_deref().is_some_and(|owner| host.earlier.stands(owner)) {
      return read::<End>(&place.join(END)).is_some_and(|end| matches!(end.wake, Wake::Queued { .. }));
    }

    // Read only now, the owner known gone or the call let go: what it wrote of the end is all there is.
    let end = read::<End>(&place.join(END));

    if end.as_ref().is_some_and(|end| matches!(end.wake, Wake::Queued { .. })) {
      return true;
    }

    self.own(&mut request, Some(host.drain.instance()));

    match end {
      Some(end) => {
        tokio::spawn(Arc::clone(self).deliver(Arc::clone(host), request, end, None));
      }
      None => self.left_running(host, records, request),
    }

    true
  }

  // The record kept under its new owner, or none.
  fn own(&self, request: &mut Kept, owner: Option<&str>) {
    request.host = owner.map(str::to_owned);

    if let Err(why) = keep(&self.place(&request.id).join(REQUEST), request) {
      eprintln!("mcp-host: the owner of `{}` could not be kept: {why}", request.id);
    }
  }

  // A stopping host's call let go, everything it came to already kept, for the serving host to take over.
  fn let_go(&self, mut request: Kept) {
    self.own(&mut request, None);
    self.running.lock().expect("the running calls are held").remove(&request.id);
  }

  // One call the previous host left with no end.
  fn left_running(self: &Arc<Self>, host: &Arc<Host>, records: &Records, request: Kept) {
    let taken_up = host
      .every()
      .iter()
      .any(|entry| entry.full_name() == request.tool && entry.taken_up_again());
    let ended = if !taken_up {
      lost(&request.tool)
    } else if let Some(session) = records.by_id(&request.session) {
      let cancelled = self.enter(&request.id);
      let asked = taken_up_under(Arc::clone(host), session, request.clone(), self.tries.first_wait);

      self.run(Arc::clone(host), request, cancelled, true, asked);
      return;
    } else {
      ("cancelled", line(&format!("{} was cancelled: its caller is gone", request.tool)))
    };
    let end = self.keep_end(&request.id, ended);

    tokio::spawn(Arc::clone(self).deliver(Arc::clone(host), request, end, None));
  }

  // The call `id` entered among the running ones, answering the cancel its run waits for.
  fn enter(&self, id: &str) -> Cancelled {
    let (canceller, cancelled) = tokio::sync::oneshot::channel::<Cancel>();

    self
      .running
      .lock()
      .expect("the running calls are held")
      .insert(id.to_owned(), Some(canceller));

    cancelled
  }

  // The end of `id` kept, its wake owed.
  fn keep_end(&self, id: &str, (state, summary): (&str, String)) -> End {
    let end = End {
      ended_at: now_ms() as i64,
      state: state.to_owned(),
      summary,
      wake: Wake::fresh(),
    };

    if let Err(why) = keep(&self.place(id).join(END), &end) {
      eprintln!("mcp-host: the end of `{id}` could not be kept: {why}");
    }

    end
  }

  // The run of one entered call in a task of its own, to what `asked` comes to or the cancel before it. A call
  // that may be taken up again is let go with no end at the host's stop, for the serving host; dropping the
  // asking ends the call's process group, as a caller's going does.
  fn run(
    self: &Arc<Self>,
    host: Arc<Host>,
    request: Kept,
    cancelled: Cancelled,
    taken_up_again: bool,
    asked: impl Future<Output = Ran> + Send + 'static,
  ) {
    let calls = Arc::clone(self);
    let finishing = host.drain.finishing();
    let resumable = taken_up_again.then(|| host.drain.resumable());

    tokio::spawn(async move {
      let started = Instant::now();
      // A canceller let go of without a cancel leaves the asking to answer.
      let came = tokio::select! {
        biased;
        Ok(cancel) = cancelled => Some((Some(Err(Refusal::Cancelled(cancel.why))), Some(cancel.told))),
        () = host.drain.stopping(), if taken_up_again => None,
        ran = asked => Some((ran, None)),
      };
      // The asking itself ends at the stop too, and may be seen to have ended before the stop is seen here.
      let came = came.filter(|(ran, _)| {
        !(taken_up_again && host.drain.is_stopping() && matches!(ran, Some(Err(Refusal::Failed(_)))))
      });
      let Some((ran, told)) = came else {
        calls.let_go(request);
        drop(resumable);
        return;
      };

      let id = &request.id;
      let ended = match ran {
        None => lost(&request.tool),
        Some(ran) => {
          let (answer, state, summary) = answered(&request.tool, ran);

          if let Err(why) = keep(&calls.place(id).join(ANSWER), &answer) {
            let spent = started.elapsed().as_millis();

            eprintln!("mcp-host: the answer of `{id}` could not be kept: {why} (after {spent} ms)");
          }

          (state, summary)
        }
      };
      let end = calls.keep_end(id, ended);

      drop(resumable);

      calls.running.lock().expect("the running calls are held").remove(id);

      if let Some(told) = told {
        let _ = told.send(());
      }

      calls.deliver(host, request, end, Some(finishing)).await;
    });
  }

  fn folder(&self) -> PathBuf {
    self.data_root.join(FOLDER)
  }

  fn place(&self, id: &str) -> PathBuf {
    self.folder().join(id)
  }

  /// The call `asked` started: its request kept, its run under way, and the id and state answered. The tool is
  /// resolved first, so an unknown tool or one the session does not hold is refused before anything is kept.
  pub async fn start(
    self: &Arc<Self>,
    host: Arc<Host>,
    session: Arc<Session>,
    under: String,
    asked: Asked,
  ) -> Result<Value, HostError> {
    let Some(found) = host.find_full(&session, &asked.tool, true) else {
      return Err(HostError::UnknownEntry(asked.tool));
    };
    let id = new_id(&asked.tool);
    let request = Kept {
      id: id.clone(),
      session: under,
      tool: asked.tool,
      reached_by: found.reached_by().name().to_owned(),
      arguments: asked.arguments.clone(),
      memory: asked.memory,
      room: asked.room,
      agent: asked.agent,
      via: asked.via,
      started_at: now_ms() as i64,
      host: Some(host.drain.instance().to_owned()),
    };
    let place = self.place(&id);

    keep(&place.join(REQUEST), &request)?;

    let cancelled = self.enter(&id);
    let taken_up_again = found.taken_up_again();
    let arguments = Value::Object(asked.arguments);
    let attempted = {
      let host = Arc::clone(&host);

      async move { Some(host.attempt(&found, &session, arguments).await) }
    };

    self.run(host, request, cancelled, taken_up_again, attempted);

    Ok(json!({ "id": id, "state": "running", "record": place.display().to_string() }))
  }

  /// One call cancelled by the issuer, as `POST /uses/{id}/cancel` asks: a call still running ended where it stands
  /// and kept `cancelled`, its summary saying so with `reason` where one is given, its wake owed as any end's is; a
  /// call that already ended left as it stands. One a stopped host owns is asked of that host. Answers the call as
  /// `one` does once its end is kept, or none where the host keeps no call of that id; fails where the owner did not
  /// answer.
  pub async fn cancel(
    self: &Arc<Self>,
    host: &Arc<Host>,
    records: &Records,
    id: &str,
    reason: Option<&str>,
  ) -> Result<Option<Value>, String> {
    let place = self.place(id);
    let Some(request) = read::<Kept>(&place.join(REQUEST)).filter(|_| readable(id)) else {
      return Ok(None);
    };

    if self.theirs().contains(id) {
      if let Some(owner) = &request.host
        && read::<End>(&place.join(END)).is_none()
      {
        host.earlier.cancel_use(owner, id, reason).await?;
      }

      // Let go meanwhile, it is this host's to cancel.
      let mut theirs = self.theirs();

      if theirs.contains(id) && self.take_over(host, records, id) {
        theirs.remove(id);
      }
    }

    let canceller = self
      .running
      .lock()
      .expect("the running calls are held")
      .get_mut(id)
      .and_then(Option::take);

    if let Some(canceller) = canceller {
      let why = cancelled_by_issuer(&request.tool, reason);
      let (told, kept) = tokio::sync::oneshot::channel();

      if canceller.send(Cancel { why, told }).is_ok() {
        // The end is kept before the call leaves the running ones; a call that answered meanwhile ends as it did.
        let _ = kept.await;
      }
    }

    Ok(self.one(id))
  }

  /// Every call kept, oldest first, each as `one` answers it.
  pub fn list(&self) -> Vec<Value> {
    let mut calls: Vec<Value> = std::fs::read_dir(self.folder())
      .into_iter()
      .flatten()
      .filter_map(Result::ok)
      .filter_map(|entry| self.one(entry.file_name().to_str()?))
      .collect();

    calls.sort_by_key(|call| call["startedAt"].as_i64().unwrap_or(0));

    calls
  }

  /// One call as it stands: its request, its state, and its end where it has one.
  pub fn one(&self, id: &str) -> Option<Value> {
    if !readable(id) {
      return None;
    }

    let place = self.place(id);
    let request: Kept = read(&place.join(REQUEST))?;
    // A call runs here or is one followed, owned by a stopped host or let go by it just now. Asked before the end
    // is read, so a call found doing neither has its end on disk already where it has one.
    let runs = self.theirs().contains(id)
      || self.running.lock().expect("the running calls are held").contains_key(id);
    let end: Option<End> = read(&place.join(END));
    let state = match &end {
      Some(end) => end.state.clone(),
      None if runs => "running".to_owned(),
      None => "lost".to_owned(),
    };
    let mut answer = serde_json::to_value(Kept {
      host: None,
      ..request
    })
    .ok()?;

    answer["state"] = json!(state);

    if let Some(end) = end {
      answer["endedAt"] = json!(end.ended_at);
      answer["summary"] = json!(end.summary);
      answer["wake"] = serde_json::to_value(&end.wake).ok()?;
    }

    Some(answer)
  }

  // The wake of `end` asked until the receiver queues it, the end kept again after every try. The first try is
  // made while `held` holds the host's stop; a stopping host tries no more once one has failed, and lets the call go
  // with its wake owed for the host that serves.
  async fn deliver(self: Arc<Self>, host: Arc<Host>, request: Kept, mut end: End, mut held: Option<Held>) {
    let place = self.place(&request.id).join(END);
    let mut wait = self.tries.first_wait;

    loop {
      let tries = end.wake.tries() + 1;
      let asked =
        tokio::time::timeout(self.tries.span, self.awake(&request, &end.state, &end.summary)).await;
      let failed = match asked {
        Ok(Ok(id)) => {
          end.wake = Wake::Queued { id };
          None
        }
        Ok(Err(why)) => Some(why),
        Err(_) => Some(format!("the receiver did not answer within {} ms", self.tries.span.as_millis())),
      };

      if let Some(why) = &failed {
        eprintln!("mcp-host: the wake of `{}` failed its try {tries}: {why}", request.id);
        end.wake = Wake::Owed {
          pending: true,
          tries,
          error: Some(why.clone()),
        };
      }

      if let Err(why) = keep(&place, &end) {
        eprintln!("mcp-host: the end of `{}` could not be kept: {why}", request.id);
      }

      if failed.is_none() {
        return;
      }

      if host.drain.is_stopping() {
        return self.let_go(request);
      }

      drop(held.take());

      tokio::select! {
        () = tokio::time::sleep(wait) => {}
        () = host.drain.stopping() => return self.let_go(request),
      }

      wait = (wait * 2).min(LONGEST_WAIT);
    }
  }

  // The agent woken: the receiver is asked to queue a fact naming the call in the caller's room.
  async fn awake(&self, request: &Kept, state: &str, summary: &str) -> Result<i64, String> {
    let address = published("RECEIVER_ADDRESS", &self.data_root, "env/receiver.env")
      .ok_or("no receiver address: RECEIVER_ADDRESS is set nowhere")?;
    // The receiver takes the host's own key as its bearer, which the data root holds where the unit was installed
    // under the account service; the receiver's token is the old road, for a data root that holds none and
    // for a receiver that refuses the key.
    let token = published("RECEIVER_TOKEN", &self.data_root, "env/receiver.env");
    let (first, old) = match bmo_chain::identity_key(&self.data_root, crate::chain::NAMESPACE) {
      Ok(key) => (key, token),
      Err(_) => (
        token.ok_or("no receiver token: RECEIVER_TOKEN is set nowhere, and the host holds no key")?,
        None,
      ),
    };
    let body = fact(request, state, summary);
    let (mut status, mut said) = post_json(&address, "/instructions", &first, &body).await?;

    if let Some(old) = old
      && matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
    {
      (status, said) = post_json(&address, "/instructions", &old, &body).await?;
    }

    queued(status, &said)
  }
}

/// A fresh id for a call of `tool`: its namespace and name joined by `-`, then eight hexadecimal digits.
fn new_id(tool: &str) -> String {
  let named: String = tool
    .chars()
    .map(|character| if well_formed(character) { character } else { '-' })
    .collect();
  let nonce = RandomState::new().hash_one(SystemTime::now()) as u32;

  format!("{named}-{nonce:08x}")
}

// Whether `id` can name a call: letters, digits, `_` and `-` alone.
fn readable(id: &str) -> bool {
  !id.is_empty() && id.chars().all(well_formed)
}

fn well_formed(character: char) -> bool {
  character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

// A call an earlier host left running, asked again under its record with the moment it was first asked, once the
// account service has answered for the session and the tool; the wait between tries doubles to a minute.
async fn taken_up_under(
  host: Arc<Host>,
  session: Arc<Session>,
  request: Kept,
  first_wait: Duration,
) -> Ran {
  let mut wait = first_wait;
  // What the session reaches is found only once its person is judged.
  let entry = loop {
    if host.account.renew(&session).await {
      let entry = host.find_full(&session, &request.tool, true)?;

      if host.account.judge_unheld(&entry.tool, &entry.capabilities()).await.is_ok() {
        break entry;
      }
    }

    tokio::time::sleep(wait).await;
    wait = (wait * 2).min(LONGEST_WAIT);
  };
  let arguments = Value::Object(request.arguments);
  let first_asked_at = u64::try_from(request.started_at).ok();

  Some(host.attempt_again(&entry, &session, arguments, first_asked_at).await)
}

// The end of a call that stood running when its host died.
fn lost(tool: &str) -> (&'static str, String) {
  ("lost", line(&format!("{tool} was lost: its host died before it ended")))
}

// What a run's answer is kept as, and the state and summary of its end.
fn answered(tool: &str, ran: Result<Value, Refusal>) -> (Value, &'static str, String) {
  let refusal = match ran {
    Ok(result) => {
      let summary = answered_summary(tool, &result);

      return (result, "done", summary);
    }
    Err(refusal) => refusal,
  };
  let why = refusal.said().to_owned();
  let (code, state) = match &refusal {
    Refusal::Misfit(_) => ("arguments-misfit", "refused"),
    Refusal::Denied(_) => ("grant-refused", "refused"),
    Refusal::Unheld(_) => ("capability-refused", "refused"),
    Refusal::Withheld(_) => ("app-withheld", "refused"),
    Refusal::Failed(_) => ("tool-failed", "refused"),
    Refusal::Cancelled(_) => ("cancelled", "cancelled"),
  };
  let summary = match refusal {
    Refusal::Cancelled(_) => line(first_line(&why)),
    _ => line(&format!("{tool} was refused: {code}: {}", first_line(&why))),
  };

  (json!({ "code": code, "error": why }), state, summary)
}

// The line a wake carries for an answer: the tool and the first line of the first text it answered.
fn answered_summary(tool: &str, result: &Value) -> String {
  let first = result["content"]
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|piece| piece["text"].as_str())
    .next()
    .unwrap_or_default();

  line(&format!("{tool} answered: {}", first_line(first)))
}

fn first_line(text: &str) -> &str {
  text.lines().next().unwrap_or_default()
}

fn line(text: &str) -> String {
  text.chars().take(SUMMARY_CHARS).collect()
}

// The fact a call's end is queued as: the call named, its state, its summary, and what the caller asked to be
// handed back. The answer itself is read through the tool host's own route, `use/<id>`.
fn fact(request: &Kept, state: &str, summary: &str) -> Value {
  json!({
    "agentName": request.agent,
    "room": request.room,
    "said": {
      "fact": {
        "use": request.id,
        "tool": request.tool,
        "state": state,
        "summary": summary,
        "memory": request.memory,
      },
      "order": null,
    },
    "sort": SORT,
    "summary": summary,
    "kind": null,
    "expiresAt": null,
    "events": [],
    "ridesUntil": null,
    "via": request.via,
    "run": null,
  })
}

// A variable of the environment, else the value the env file `file` under `root` gives it.
fn published(name: &str, root: &Path, file: &str) -> Option<String> {
  std::env::var(name).ok().filter(|value| !value.is_empty()).or_else(|| {
    dotenvy::from_path_iter(root.join(file))
      .ok()?
      .filter_map(Result::ok)
      .find(|(key, _)| key == name)
      .map(|(_, value)| value)
      .filter(|value| !value.is_empty())
  })
}

// One JSON body posted to the receiver, answering its status and the JSON it said.
async fn post_json(
  address: &str,
  path: &str,
  token: &str,
  body: &Value,
) -> Result<(StatusCode, Value), String> {
  let call = Call {
    service: "receiver",
    address,
    method: "POST",
    token,
    headers: &[],
    body: body.to_string(),
  };

  exchange(call, |_| path.to_owned(), Some("the wake")).await
}

// The id of the instruction the receiver queued, or why its answer is no queuing.
fn queued(status: StatusCode, said: &Value) -> Result<i64, String> {
  if status != StatusCode::OK && status != StatusCode::CREATED {
    return Err(format!(
      "the receiver answered {status}: {}: {}",
      said["code"].as_str().unwrap_or("refused"),
      said["error"].as_str().unwrap_or_default()
    ));
  }

  said["id"]
    .as_i64()
    .ok_or_else(|| format!("the receiver answered {status} with no instruction id"))
}

/// `value` kept as JSON at `path`, readable by the host's user alone, written whole or not at all.
fn keep(path: &Path, value: &impl Serialize) -> Result<(), HostError> {
  use std::os::unix::fs::DirBuilderExt as _;

  if let Some(folder) = path.parent() {
    std::fs::DirBuilder::new()
      .recursive(true)
      .mode(0o700)
      .create(folder)
      .map_err(|why| HostError::Unwritable(format!("{}: {why}", folder.display())))?;
  }

  let text = serde_json::to_string_pretty(value).map_err(|why| HostError::Unwritable(why.to_string()))?;

  files::write_private(path, format!("{text}\n").as_bytes())
    .map_err(|why| HostError::Unwritable(format!("{}: {why}", path.display())))
}

// The JSON kept at `path`, where it stands and reads.
fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
  serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

// The records a page of calls answers with, in the order the calls were asked.
pub fn page(calls: Vec<Value>) -> Value {
  json!({ "items": calls })
}
