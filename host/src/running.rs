//! How a placed tool is run (docs/mcp-host.md, 「A call」 and 「Shared helpers」): a process per call handed its
//! call on standard input, or one MCP server per record; each in a clean environment, with a call-back socket of
//! its own into the host and the sockets of the shared helpers it names. A record keeps its servers and helpers
//! until it goes or a newer one takes their place at one of its calls.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bmo_tool::manifest::Mode;
use bmo_tool::protocol::{Asked, CallBack, Handed, START_VARIABLE};
use bmo_tool::{Answer, Kept, Reach, Session};
use rmcp::model::CallToolRequestParams;
use rmcp::service::{Peer, RunningService};
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::{Mutex, watch};
use tokio::task::{JoinHandle, JoinSet};

use crate::caller::record_gone;
use crate::drain::{Call, Count, Held};
use crate::handler::{Host, unknown};
use crate::placed::{Placed, PlacedTool};

// How many lines of what a failed call wrote on standard error its answer carries.
const SAID_LINES: usize = 5;

// How long a call's output is still read once its process has ended, where what it started keeps it open.
const OUTPUT_GRACE: Duration = Duration::from_secs(1);

/// A tool result in the protocol's shape, saying the call failed and why.
pub fn failed(why: impl std::fmt::Display) -> Value {
  serde_json::to_value(Answer::failure(why)).unwrap_or(Value::Null)
}

// A fresh name, for a socket no other call holds.
fn fresh(prefix: &str) -> String {
  let bytes: [u8; 8] = rand::random();

  format!("{prefix}-{}.sock", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
}

/// The variables of the host's own environment every call is handed, where the host holds them.
const KEPT: [&str; 3] = ["PATH", "HOME", "XDG_RUNTIME_DIR"];

/// The command a placed tool's run words name: started in its placed folder, the first word read there where a
/// file of that name stands in it, in a clean environment, each layer laid over the one before it — the host's
/// path, home and runtime directory and each variable the host is told to pass on, where it holds them; the
/// record's variables; and those its variables file holds, read afresh — its own process group, ended with the
/// host.
fn command(host: &Host, tool: &PlacedTool, session: &Session) -> Command {
  let run = &tool.manifest.tool.run;
  let own = tool.dir.join(&run[0]);
  let program = if own.is_file() { own.into_os_string() } else { run[0].clone().into() };
  let mut command = Command::new(program);

  command.args(&run[1..]).current_dir(&tool.dir);
  clean_environment(&mut command, host.pass_env.iter().map(String::as_str));
  command.envs(&session.variables);

  match session.file_variables() {
    Ok(variables) => {
      command.envs(variables);
    }
    Err(why) => eprintln!("mcp-host: {} adds nothing: {why}", tool.folder),
  }

  ended_with_host(&mut command);
  command
}

/// A command's environment emptied, then given what every tool's process keeps of the host's and the variables
/// `passed` names, each where the host holds it.
pub(crate) fn clean_environment<'a>(command: &mut Command, passed: impl IntoIterator<Item = &'a str>) {
  command.env_clear();

  for kept in KEPT.into_iter().chain(passed) {
    if let Some(value) = std::env::var_os(kept) {
      command.env(kept, value);
    }
  }
}

/// A command started in a process group of its own, ended when the host ends.
pub fn ended_with_host(command: &mut Command) {
  command.process_group(0).kill_on_drop(true);

  // SAFETY: the closure runs in the child between fork and exec and calls `prctl` alone, which is
  // async-signal-safe; it asks the kernel to end the child when the host ends.
  unsafe {
    command.pre_exec(|| {
      libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
      Ok(())
    });
  }
}

// The process group of one call, ended when it is dropped while still held.
struct Group(Option<u32>);

impl Drop for Group {
  fn drop(&mut self) {
    end_group(self.0);
  }
}

// Every process of a group ended.
fn end_group(pid: Option<u32>) {
  if let Some(pid) = pid.and_then(|pid| i32::try_from(pid).ok()) {
    // SAFETY: `killpg` only sends a signal; a group already gone is answered with an error, ignored here.
    unsafe {
      libc::killpg(pid, libc::SIGKILL);
    }
  }
}

/// A call's own socket into the host, taken away as it is dropped.
pub struct CallBackSocket {
  pub path: PathBuf,
  task: JoinHandle<()>,
}

impl Drop for CallBackSocket {
  fn drop(&mut self) {
    self.task.abort();
    let _ = std::fs::remove_file(&self.path);
  }
}

/// A call-back socket bound for `session`: each connection asks one thing on one line and is answered on one,
/// under the same record and through the same checks as the session's own calls.
pub fn call_back(host: &Arc<Host>, session: &Session) -> std::io::Result<CallBackSocket> {
  std::fs::create_dir_all(&host.placed.sockets)?;

  let path = host.placed.sockets.join(fresh("call"));
  let listener = UnixListener::bind(&path)?;
  let host = host.clone();
  let session = Arc::new(session.clone());
  // Each connection's asking is held in the socket's own task, so the socket taken away as its call ends takes
  // every call made through it along.
  let task = tokio::spawn(async move {
    let mut asking = JoinSet::new();

    loop {
      tokio::select! {
        accepted = listener.accept() => {
          let Ok((stream, _)) = accepted else {
            break;
          };

          asking.spawn(answer_connection(host.clone(), session.clone(), stream));
        }
        Some(_) = asking.join_next(), if !asking.is_empty() => {}
      }
    }

    while asking.join_next().await.is_some() {}
  });

  Ok(CallBackSocket { path, task })
}

// One connection to a call-back socket: one thing asked on one line, answered on one.
async fn answer_connection(host: Arc<Host>, session: Arc<Session>, stream: UnixStream) {
  let (reading, mut writing) = stream.into_split();
  let mut line = String::new();

  if BufReader::new(reading).read_line(&mut line).await.is_err() {
    return;
  }

  let said = match serde_json::from_str::<CallBack>(&line) {
    Ok(asked) => answer_call_back(&host, &session, asked).await,
    Err(why) => failed(format!("the call-back socket was asked what it does not read: {why}")),
  };
  let _ = writing.write_all(format!("{said}\n").as_bytes()).await;
}

// What a call-back socket answers: a call by full name, or which entry claims an address.
fn answer_call_back<'a>(
  host: &'a Arc<Host>,
  session: &'a Session,
  asked: CallBack,
) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
  Box::pin(async move {
    match asked {
      CallBack::Call { entry, arguments } => match host.find_full(session, &entry, true) {
        Some(found) => {
          host.answer(&found, session, arguments).await.unwrap_or_else(|why| failed(why.message))
        }
        None => failed(unknown(&entry)),
      },
      CallBack::Claim { address } => host.claim(session, &address).await,
    }
  })
}

/// What a call whose caller is gone fails with (docs/mcp-host.md, 「The host's stop」).
pub const CALLER_GONE: &str = "it was cancelled: its caller is gone";

/// Why one thing asked of a placed entry came to no answer.
#[derive(Debug, thiserror::Error)]
pub enum Unanswered {
  /// The issuer let the call go.
  #[error("{0}")]
  Cancelled(String),
  /// Anything else, as the sentence says.
  #[error("{0}")]
  Failed(String),
}

/// One placed entry asked one thing under a record, answered as the tool answered or with why it did not: a
/// call through a process of its own or the record's server, each with what it needs started first. It ends with
/// its record or as the issuer cancels it, and a call of an entry that does not hold the host's stop ends at the
/// stop.
pub async fn ask(
  host: &Arc<Host>,
  tool: &Arc<PlacedTool>,
  session: &Session,
  asked: Asked,
) -> Result<Value, Unanswered> {
  let holds = !ends_at_stop(tool, &asked);
  let mut held =
    holds.then(|| host.drain.call(asked_name(tool, &asked).to_owned(), session.holder_name.clone()));
  // Dropping the asking ends its process group, so no ending leaves a process of the call behind.
  let answered = tokio::select! {
    biased;
    why = cancelled(held.as_mut()) => Err(Unanswered::Cancelled(why)),
    answer = asking(host, tool, session, asked) => answer.map_err(Unanswered::Failed),
    () = record_gone(session) => Err(Unanswered::Failed(CALLER_GONE.to_owned())),
    () = host.drain.stopping(), if !holds => Err(Unanswered::Failed("the host stopped while it ran".to_owned())),
  };

  drop(held);
  answered
}

// Ends as the call in hand is cancelled; never for a call the host does not hold.
async fn cancelled(held: Option<&mut Call>) -> String {
  match held {
    Some(call) => call.cancelled().await,
    None => std::future::pending().await,
  }
}

// What a call in hand is named as: the entry it asks, or the tool for a resource listing or read.
fn asked_name<'a>(tool: &'a PlacedTool, asked: &'a Asked) -> &'a str {
  match asked {
    Asked::Call { entry, .. } | Asked::Claim { entry, .. } => entry,
    _ => &tool.manifest.tool.name,
  }
}

// Whether what is asked is a call of an entry declaring that it does not hold the host's stop.
fn ends_at_stop(tool: &PlacedTool, asked: &Asked) -> bool {
  let Asked::Call { entry, .. } = asked else {
    return false;
  };

  tool
    .manifest
    .entries
    .iter()
    .any(|declared| declared.ends_at_stop && declared.full_name() == *entry)
}

async fn asking(
  host: &Arc<Host>,
  tool: &Arc<PlacedTool>,
  session: &Session,
  asked: Asked,
) -> Result<Value, String> {
  // A personal tool is relayed to its owner's runner (docs/mcp-host.md, 「Personal tools」).
  if let Some(owner) = &tool.owner {
    let result = relayed(host, tool, owner, session, asked).await;

    host.placed.sweep();
    return result;
  }

  // An external server's tool is asked for its calls alone, on its registration's connection.
  if let Some(external) = &tool.external {
    return match asked {
      Asked::Call {
        entry, arguments, ..
      } => external.call(&entry, arguments).await,
      _ => Err("an external server's tool is asked for its calls alone".to_owned()),
    };
  }

  let keeping = session.kept.get_or_keep(Placements::default);
  // A claim reads the address alone, so no helper is started for it. The helpers are held until the call is over.
  let (shared, _helpers) = match asked {
    Asked::Claim { .. } => (BTreeMap::new(), Vec::new()),
    _ => keeping.helpers(host, tool, session).await?,
  };

  if let (
    Mode::Server,
    Asked::Call {
      entry, arguments, ..
    },
  ) = (tool.manifest.tool.mode, &asked)
  {
    let name = entry.rsplit('/').next().unwrap_or(entry).to_owned();

    return keeping.served(host, tool, session, shared, name, arguments.clone()).await;
  }

  let callback =
    call_back(host, session).map_err(|why| format!("its call-back socket could not be bound: {why}"))?;
  let mut handed = Handed::new(asked, session.clone());

  handed.callback = Some(callback.path.clone());
  handed.shared = shared;

  let result = once(host, tool, session, &handed).await;

  drop(callback);
  // A version a take or an upgrade retired while this call ran is taken away once nothing else holds it.
  host.placed.sweep();
  result
}

// One call of a personal tool relayed to its owner's runner: the host's relay started in the tool's placed folder at
// home, in a clean environment of the host's path, home and runtime directory alone, and handed the call on standard
// input as any tool's executable is. The tool is handed its record without its variables, and with no call-back
// socket or helper, since it runs on its owner's machine; the relay is told the owner, the tool, its version, its
// run words, the runner the record names, and what its manifest's `[permissions]` names where the record's reach
// lets the tool have it, the call being refused where it does not.
async fn relayed(
  host: &Host,
  tool: &PlacedTool,
  owner: &str,
  session: &Session,
  asked: Asked,
) -> Result<Value, String> {
  let Asked::Call { .. } = asked else {
    return Err("a personal tool is asked for its calls alone".to_owned());
  };
  let Some(runner) = &session.runner else {
    return Err("the session's record names no runner its owner's personal tools run on".to_owned());
  };
  let Some((program, words)) = host.placed.relay.split_first() else {
    return Err(
      "the host names no relay: the path of its own binary, beside which `bmo-pocket relay` stands, does not read"
        .to_owned(),
    );
  };
  let permissions = &tool.manifest.permissions;

  if permissions.asks() {
    let reach = match session.personal_reach() {
      Ok(Some(reach)) => reach,
      Ok(None) => host.account.personal_reach(session),
      Err(why) => {
        eprintln!(
          "mcp-host: the record held by {} reaches neither the network nor a secret: {why}",
          session.holder_name
        );
        Reach::default()
      }
    };

    for (asks, reaches, what) in [
      (!permissions.network.is_empty(), reach.network, "the network"),
      (!permissions.secrets.is_empty(), reach.secrets, "a secret"),
    ] {
      if asks && !reaches {
        return Err(format!(
          "tools/{} asks for {what}, which the organisation does not allow this person's personal apps",
          tool.folder
        ));
      }
    }
  }

  let secret_space = match (&session.secret_space, permissions.secrets.is_empty()) {
    (_, true) => None,
    (Some(space), false) => Some(space.clone()),
    (None, false) => {
      return Err(format!(
        "tools/{} names secrets, and the session's record names no secret space to hand them from",
        tool.folder
      ));
    }
  };
  let request = crate::relay::Request {
    owner: owner.to_owned(),
    tool: tool.folder.clone(),
    version: tool.version(),
    run: tool.manifest.tool.run.clone(),
    runner: runner.clone(),
    network: permissions.network.clone(),
    secrets: permissions.secrets.clone(),
    secret_space,
  };
  let request =
    serde_json::to_string(&request).map_err(|why| format!("the relay could not be asked: {why}"))?;
  let record = Session {
    variables: BTreeMap::new(),
    variables_file: None,
    ..session.clone()
  };
  let handed = Handed::new(asked, record);
  let mut command = Command::new(program);

  command.args(words).arg(request).current_dir(&tool.dir);
  clean_environment(&mut command, []);
  ended_with_host(&mut command);
  run_once(command, tool, &handed).await
}

// One process run to its end for one thing asked, its answer read off its standard output.
async fn once(host: &Host, tool: &PlacedTool, session: &Session, handed: &Handed) -> Result<Value, String> {
  run_once(command(host, tool, session), tool, handed).await
}

// One process of a command run to its end for one thing asked, its answer read off its standard output.
async fn run_once(mut command: Command, tool: &PlacedTool, handed: &Handed) -> Result<Value, String> {
  let input = serde_json::to_vec(handed).map_err(|why| format!("the call could not be written: {why}"))?;
  let mut child = command
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|why| format!("tools/{} could not be started: {why}", tool.folder))?;
  // Ended with its whole group unless it ends of itself: a call whose caller goes away and drops the asking
  // leaves nothing it started behind.
  let mut group = Group(child.id());

  // Written beside the reading of its answer, so a call that answers before it has read everything never
  // waits on a full pipe.
  if let Some(mut stdin) = child.stdin.take() {
    tokio::spawn(async move {
      let _ = stdin.write_all(&input).await;
    });
  }

  let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
    return Err("its output could not be read".to_owned());
  };
  let done = finished(&mut child, &mut group, stdout, stderr)
    .await
    .map_err(|why| format!("its process could not be read: {why}"))?;
  let stderr = String::from_utf8_lossy(&done.stderr);

  for line in stderr.lines() {
    eprintln!("mcp-host: tools/{}: {line}", tool.folder);
  }

  let said: Vec<&str> = stderr
    .trim()
    .lines()
    .rev()
    .take(SAID_LINES)
    .collect::<Vec<_>>()
    .into_iter()
    .rev()
    .collect();
  let ended = || {
    let code = done.status.code().map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"));

    if said.is_empty() {
      format!("it ended with {code}")
    } else {
      format!("it ended with {code}: {}", said.join("\n"))
    }
  };

  if !done.status.success() {
    return Err(ended());
  }

  serde_json::from_slice(&done.stdout).map_err(|why| format!("its answer does not read: {why}"))
}

// What a process ended as and what it wrote until then.
struct Finished {
  status: ExitStatus,
  stdout: Vec<u8>,
  stderr: Vec<u8>,
}

// One process waited to its end, its output read beside the wait so a full pipe never stops it. The end is the
// process's own: an output something it started still holds open is read for `OUTPUT_GRACE` more, then drained
// unread, so that descendant goes on without meeting a closed pipe.
async fn finished(
  child: &mut Child,
  group: &mut Group,
  mut stdout: ChildStdout,
  mut stderr: ChildStderr,
) -> std::io::Result<Finished> {
  let (mut said, mut complained) = (Vec::new(), Vec::new());
  let mut left_open = false;
  let status = {
    let reading =
      async { tokio::try_join!(gather(&mut stdout, &mut said), gather(&mut stderr, &mut complained)) };
    let mut reading = std::pin::pin!(reading);

    tokio::select! {
      read = &mut reading => {
        read?;

        let status = child.wait().await?;

        group.0 = None;
        status
      }
      status = child.wait() => {
        let status = status?;

        // Let go before the reading goes on, so a caller going now leaves what the process started alone.
        group.0 = None;

        match tokio::time::timeout(OUTPUT_GRACE, reading).await {
          Ok(read) => {
            read?;
          }
          Err(_) => left_open = true,
        }

        status
      }
    }
  };

  if left_open {
    tokio::spawn(async move {
      let (mut out, mut err) = (tokio::io::sink(), tokio::io::sink());
      let _ = tokio::join!(tokio::io::copy(&mut stdout, &mut out), tokio::io::copy(&mut stderr, &mut err));
    });
  }

  Ok(Finished {
    status,
    stdout: said,
    stderr: complained,
  })
}

// Reads a pipe into `into` until every writer of it has closed it.
async fn gather(pipe: &mut (impl AsyncRead + Unpin), into: &mut Vec<u8>) -> std::io::Result<()> {
  while pipe.read_buf(into).await? > 0 {}

  Ok(())
}

// A record's server of one placed tool, holding the version it started from and handed these helpers' sockets
// for as long as it runs.
struct Server {
  peer: Peer<RoleClient>,
  running: std::sync::Mutex<Option<RunningService<RoleClient, ()>>>,
  _callback: CallBackSocket,
  tool: Arc<PlacedTool>,
  shared: BTreeMap<String, PathBuf>,
  calls: Count,
}

impl Server {
  async fn end(&self) {
    let running = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();

    if let Some(running) = running {
      let _ = running.cancel().await;
    }
  }
}

// A record's running shared helper, holding the version it started from for as long as it runs.
struct Helper {
  child: Child,
  socket: PathBuf,
  tool: Arc<PlacedTool>,
  calls: Count,
}

impl Helper {
  // Asked to end, and waited for until it has ended, so it ends what it holds outside its own group — the
  // branches it opened give their pool places back — then whatever it left standing in its group ended, and
  // its socket taken away.
  async fn end(mut self) {
    if let Some(pid) = self.child.id().and_then(|pid| i32::try_from(pid).ok()) {
      // SAFETY: a signal to the helper this record started, which has not been waited for, so its pid is its own.
      unsafe {
        libc::kill(pid, libc::SIGTERM);
      }

      let _ = self.child.wait().await;
      end_group(Some(pid as u32));
    }

    let _ = self.child.start_kill();
    let _ = std::fs::remove_file(&self.socket);
  }
}

/// What a record keeps of its placed tools: each server tool's server and each shared helper, ended with it, and
/// each one a newer took the place of, ended once the calls holding it are over.
#[derive(Default)]
pub struct Placements {
  servers: Mutex<BTreeMap<String, Arc<Server>>>,
  helpers: Mutex<BTreeMap<String, Helper>>,
  retiring: std::sync::Mutex<JoinSet<()>>,
  closing: watch::Sender<bool>,
}

impl Kept for Placements {
  fn close(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
    Box::pin(async move {
      self.closing.send_replace(true);

      for (_, server) in std::mem::take(&mut *self.servers.lock().await) {
        server.end().await;
      }

      for (_, helper) in std::mem::take(&mut *self.helpers.lock().await) {
        helper.end().await;
      }

      let mut retiring =
        std::mem::take(&mut *self.retiring.lock().unwrap_or_else(std::sync::PoisonError::into_inner));

      while retiring.join_next().await.is_some() {}
    })
  }
}

// Waits for a helper to say on its standard output that it listens, or to end without saying so.
async fn listening(child: &mut Child) -> Result<(), String> {
  let Some(stdout) = child.stdout.take() else {
    return Err("its output could not be read".to_owned());
  };
  let mut lines = BufReader::new(stdout).lines();

  match lines.next_line().await {
    Ok(Some(_)) => {
      // What it says after it listens goes to the log, so a full pipe never stops it.
      tokio::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
          eprintln!("mcp-host: helper: {line}")
        }
      });
      Ok(())
    }
    _ => Err("it ended before it listened".to_owned()),
  }
}

impl Placements {
  // Ends what a newer one took the place of, once no call holds it or the record goes, then takes away the
  // version it started from where that was retired.
  fn retire(&self, placed: &Arc<Placed>, calls: Count, end: impl Future<Output = ()> + Send + 'static) {
    let placed = placed.clone();
    let mut closing = self.closing.subscribe();
    let mut retiring = self.retiring.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

    while retiring.try_join_next().is_some() {}

    retiring.spawn(async move {
      tokio::select! {
        () = calls.emptied() => {}
        _ = closing.wait_for(|closing| *closing) => {}
      }

      end.await;
      placed.sweep();
    });
  }

  /// The socket of each shared helper the tool names, with the call's hold on each: each started for this record
  /// where none runs, or where the one running is of another version than is placed now.
  async fn helpers(
    &self,
    host: &Arc<Host>,
    tool: &PlacedTool,
    session: &Session,
  ) -> Result<(BTreeMap<String, PathBuf>, Vec<Held>), String> {
    let mut sockets = BTreeMap::new();
    let mut held = Vec::new();

    if tool.manifest.tool.shared.is_empty() {
      return Ok((sockets, held));
    }

    let mut helpers = self.helpers.lock().await;

    for name in &tool.manifest.tool.shared {
      let ended = helpers
        .get_mut(name)
        .is_some_and(|running| !running.child.try_wait().is_ok_and(|ended| ended.is_none()));

      if ended && let Some(gone) = helpers.remove(name) {
        gone.end().await;
      }

      let catalogue = host.placed.current();
      let running = match (helpers.entry(name.clone()), catalogue.helpers.get(name)) {
        (Entry::Occupied(running), placed)
          if placed.is_none_or(|placed| placed.dir == running.get().tool.dir) =>
        {
          running.into_mut()
        }
        (_, None) => return Err(format!("no shared helper `{name}` is placed")),
        (entry, Some(placed)) => {
          // The one running stays in its place until the newer one listens.
          let started = start_helper(host, placed, session)
            .await
            .map_err(|why| format!("the shared helper `{name}`: {why}"))?;

          match entry {
            Entry::Vacant(empty) => empty.insert(started),
            Entry::Occupied(mut running) => {
              let old = running.insert(started);

              self.retire(&host.placed, old.calls.clone(), old.end());
              running.into_mut()
            }
          }
        }
      };

      sockets.insert(name.clone(), running.socket.clone());
      held.push(running.calls.hold());
    }

    Ok((sockets, held))
  }

  /// One call of a server tool, on the record's server of it, started first where none stands of the tool's
  /// version with these helpers' sockets; a call that fails ends the server, and the next call starts it again.
  #[allow(clippy::too_many_arguments)]
  async fn served(
    &self,
    host: &Arc<Host>,
    tool: &Arc<PlacedTool>,
    session: &Session,
    shared: BTreeMap<String, PathBuf>,
    name: String,
    arguments: Value,
  ) -> Result<Value, String> {
    // The hold is named first, so it is let go after this call's own share of the server.
    let (_held, server) = {
      let mut servers = self.servers.lock().await;
      let server = match servers.entry(tool.folder.clone()) {
        Entry::Occupied(standing)
          if standing.get().tool.dir == tool.dir && standing.get().shared == shared =>
        {
          standing.get().clone()
        }
        entry => {
          let started = Arc::new(start_server(host, tool, session, shared).await?);

          match entry {
            Entry::Vacant(empty) => {
              empty.insert(started.clone());
            }
            Entry::Occupied(mut standing) => {
              let old = standing.insert(started.clone());

              self.retire(&host.placed, old.calls.clone(), async move { old.end().await });
            }
          }

          started
        }
      };

      (server.calls.hold(), server)
    };
    let mut asked = CallToolRequestParams::new(name);

    if let Value::Object(arguments) = arguments {
      asked = asked.with_arguments(arguments);
    }

    let why = match server.peer.call_tool(asked).await {
      Ok(result) => return serde_json::to_value(result).map_err(|why| why.to_string()),
      Err(why) => format!("its server failed the call: {why}"),
    };

    let mut servers = self.servers.lock().await;

    // A server a newer one took the place of is ended by its retiring.
    if servers.get(&tool.folder).is_some_and(|standing| Arc::ptr_eq(standing, &server))
      && let Some(gone) = servers.remove(&tool.folder)
    {
      gone.end().await;
    }

    Err(why)
  }
}

async fn start_helper(
  host: &Arc<Host>,
  helper: &Arc<PlacedTool>,
  session: &Session,
) -> Result<Helper, String> {
  std::fs::create_dir_all(&host.placed.sockets).map_err(|why| why.to_string())?;

  let socket = host.placed.sockets.join(fresh("helper"));
  let handed = Handed::new(
    Asked::Helper {
      socket: socket.clone(),
    },
    session.clone(),
  );
  let input = serde_json::to_vec(&handed).map_err(|why| why.to_string())?;
  let mut child = command(host, helper, session)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit())
    .spawn()
    .map_err(|why| format!("it could not be started: {why}"))?;

  if let Some(mut stdin) = child.stdin.take() {
    let _ = stdin.write_all(&input).await;
  }

  let mut started = Helper {
    child,
    socket,
    tool: helper.clone(),
    calls: Count::default(),
  };

  if let Err(why) = listening(&mut started.child).await {
    started.end().await;
    return Err(why);
  }

  Ok(started)
}

async fn start_server(
  host: &Arc<Host>,
  tool: &Arc<PlacedTool>,
  session: &Session,
  shared: BTreeMap<String, PathBuf>,
) -> Result<Server, String> {
  let callback =
    call_back(host, session).map_err(|why| format!("its call-back socket could not be bound: {why}"))?;
  let mut handed = Handed::new(Asked::Start, session.clone());

  handed.callback = Some(callback.path.clone());
  handed.shared = shared.clone();

  let start = serde_json::to_string(&handed).map_err(|why| why.to_string())?;
  let mut command = command(host, tool, session);

  command.env(START_VARIABLE, start);

  let (process, _) = TokioChildProcess::builder(command)
    .stderr(Stdio::inherit())
    .spawn()
    .map_err(|why| format!("tools/{} could not be started: {why}", tool.folder))?;
  let running = ().serve(process).await.map_err(|why| format!("its server did not start: {why}"))?;

  Ok(Server {
    peer: running.peer().clone(),
    running: std::sync::Mutex::new(Some(running)),
    _callback: callback,
    tool: tool.clone(),
    shared,
    calls: Count::default(),
  })
}

/// The arguments a claim's answer reads a page with, where it claims the page.
pub fn claimed(answer: &Value) -> Option<Value> {
  answer.get("arguments").filter(|arguments| !arguments.is_null()).cloned()
}

/// Where a call-back socket stands beside the control socket.
pub fn sockets_beside(control: &Path) -> PathBuf {
  control.parent().map_or_else(|| PathBuf::from("calls"), |dir| dir.join("calls"))
}

/// A claim answered: the entry and its arguments, or none.
pub fn claim_answer(found: Option<(String, Value)>) -> Value {
  match found {
    Some((entry, arguments)) => json!({ "entry": entry, "arguments": arguments }),
    None => json!({ "entry": null }),
  }
}
