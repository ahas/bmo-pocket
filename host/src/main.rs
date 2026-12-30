//! The tool host's binary (docs/mcp-host.md). Its verbs:
//!
//! - `serve`: the host itself — every namespace on the loopback port, behind each session's bearer
//!   token, the control socket tool sessions are issued and revoked on, and, where a port is named for it,
//!   the console face a console reads the host's screen on.
//! - `stand <serve's words>`: a launcher running `serve` as its child, which ends once a stopped host has handed
//!   over, while that host still ends what it holds.
//! - `call <namespace> <tool>`: one call of one placed tool as a session would make it, the
//!   session record as an issuer asks for it and the arguments read from standard input as
//!   `{"session": …, "arguments": …}` and the answer written to standard output as the protocol writes
//!   it. It is how a person or a test asks the tools without a session, and it reaches exactly what the
//!   host serves.

use std::ffi::OsString;
use std::fmt::Debug;
use std::fs;
use std::future::IntoFuture;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream as Socket;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::serve::Listener;
use bmo_tool::SessionRequest;
use clap::{Args, Parser, Subcommand};
use mcp_host::account::Account;
use mcp_host::async_calls::{AsyncCalls, WakeTries};
use mcp_host::catalogue::upstreams::Upstreams;
use mcp_host::console::{self, bundle_beside_binary};
use mcp_host::drain::Drain;
use mcp_host::handler::Host;
use mcp_host::held_sessions;
use mcp_host::launcher;
use mcp_host::placed::Placed;
use mcp_host::places;
use mcp_host::records::{Records, kept_token, now_ms};
use mcp_host::registry::Registry;
use mcp_host::running::sockets_beside;
use mcp_host::schedule::{self, Schedules};
use mcp_host::server::{self, Screen};
use mcp_host::standing::{self, Earlier};
use serde::Deserialize;
use serde_json::Value;
use tokio::net::{TcpListener, UnixListener};
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;

#[derive(Parser)]
#[command(
  name = "mcp-host",
  about = "The tool host: every session's MCP tools, served by bearer token."
)]
struct Cli {
  #[command(subcommand)]
  verb: Verb,
}

/// What a call reaches beyond the tool and its record: the variables of the host's own passed on.
#[derive(Args)]
struct Reach {
  /// A variable of the host's own environment every call is handed beside its own; given again for each.
  #[arg(long = "pass-env")]
  pass_env: Vec<String>,
}

#[derive(Subcommand)]
enum Verb {
  /// Serves every namespace on the loopback port, and the control socket.
  Serve {
    /// The loopback port sessions call on, which every line's configuration names; 0 takes any free one.
    #[arg(long, env = "BMO_MCP_HOST_PORT", default_value_t = 3290)]
    port: u16,
    /// The data root whose `tool-host/` directory holds the records.
    #[arg(long, env = "BMO_DATA_DIR")]
    data_root: Option<PathBuf>,
    /// The control socket; `bmo/mcp-host.sock` under the user's runtime directory by default.
    #[arg(long)]
    control: Option<PathBuf>,
    /// The file the issuer token is kept in, made where it does not stand; `tool-host/issuer-token` under the data
    /// root by default.
    #[arg(long)]
    issuer_token_file: Option<PathBuf>,
    /// How often lapsed records are dropped.
    #[arg(long, default_value_t = 60_000)]
    sweep_every_ms: u64,
    /// How often the schedules are read and those due called.
    #[arg(long, default_value_t = 1_000)]
    schedule_every_ms: u64,
    #[command(flatten)]
    reach: Reach,
    /// The placed tools' folder; where none is named, the registry's tools alone are read.
    #[arg(long)]
    tools: Option<PathBuf>,
    /// How long the changes under the tools' folder must have settled before it is read again.
    #[arg(long, default_value_t = 300)]
    settle_ms: u64,
    /// The first wait before a wake the receiver did not queue is asked again; each wait after it doubles, to a
    /// minute.
    #[arg(long, default_value_t = 1_000)]
    wake_retry_ms: u64,
    /// How long one try of a wake waits on the receiver before it counts as failed.
    #[arg(long, default_value_t = 30_000)]
    wake_try_ms: u64,
    #[command(flatten)]
    console: ConsoleFace,
    /// Started by `stand`, whose socket is this one's standard input.
    #[arg(long, hide = true)]
    under_launcher: bool,
  },
  /// Runs `serve` with these words as its child, and ends as a stopped one has handed over.
  Stand {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    serve: Vec<OsString>,
  },
  /// Calls one tool as a session would: `{"session": …, "arguments": …}` on standard input.
  Call {
    /// The namespace the tool is shown under.
    namespace: String,
    /// The tool's name.
    tool: String,
    #[command(flatten)]
    reach: Reach,
    /// The data root whose `tool-host/registry/` names the registered tools.
    #[arg(long, env = "BMO_DATA_DIR")]
    data_root: Option<PathBuf>,
    /// The placed tools' folder; where none is named, the registry's tools alone are read.
    #[arg(long)]
    tools: Option<PathBuf>,
  },
}

/// The console face (docs/api.md, 「The console face」): opened only where a port is named for it.
#[derive(Args)]
struct ConsoleFace {
  /// The loopback port a console reads the host's screen on; none opens no console face, and 0 takes any free one.
  #[arg(long, env = "BMO_MCP_HOST_CONSOLE_PORT")]
  console_port: Option<u16>,
  /// The file the console token is kept in, made where it does not stand; `tool-host/console-token` under the data
  /// root by default.
  #[arg(long)]
  console_token_file: Option<PathBuf>,
  /// The folder the console bundle's build wrote into; `console-bundle/` beside the `bin/` this binary stands in by
  /// default.
  #[arg(long)]
  console_bundle: Option<PathBuf>,
}

// The console face as it is opened: its port, and what it serves behind the console token.
struct Opened {
  port: u16,
  screen: Screen,
}

impl ConsoleFace {
  // The face opened where a port is named, its token kept and its face built from the bundle; why not where its token
  // could not be kept. A bundle that does not build a face opens none, said in the log, and the host stands on.
  fn open(self, data_root: &Path, account: &Account) -> Result<Option<Opened>, String> {
    let Some(port) = self.console_port else {
      return Ok(None);
    };
    let file = self.console_token_file.unwrap_or_else(|| data_root.join("tool-host/console-token"));
    let token = kept_token(&file)
      .map_err(|why| format!("the console token {} could not be kept: {why}", file.display()))?;
    let Some(folder) = self.console_bundle.or_else(bundle_beside_binary) else {
      eprintln!("mcp-host: no console bundle folder could be named; the console face is not opened");
      return Ok(None);
    };

    match console::face(&folder, &token, account) {
      Ok(face) => Ok(Some(Opened {
        port,
        screen: Screen { token, face },
      })),
      Err(why) => {
        eprintln!(
          "mcp-host: the console bundle in {} builds no console face, so none is opened: {why}",
          folder.display()
        );
        Ok(None)
      }
    }
  }
}

#[derive(Deserialize)]
struct Asked {
  session: SessionRequest,
  #[serde(default)]
  arguments: Value,
}

fn refused(why: impl std::fmt::Display) -> ExitCode {
  eprintln!("mcp-host: {why}");
  ExitCode::FAILURE
}

impl Reach {
  fn host(self, placed: Arc<Placed>, account: Account) -> Host {
    Host {
      placed,
      pass_env: self.pass_env,
      drain: Drain::default(),
      account,
      upstreams: Upstreams::from_env(),
      earlier: Earlier::default(),
    }
  }
}

fn main() -> ExitCode {
  match Cli::parse().verb {
    Verb::Serve {
      port,
      data_root,
      control,
      issuer_token_file,
      sweep_every_ms,
      schedule_every_ms,
      reach,
      tools,
      settle_ms,
      wake_retry_ms,
      wake_try_ms,
      console,
      under_launcher,
    } => {
      // Taken before anything is started, so no child of the host's holds the launcher's socket.
      let launcher = match under_launcher.then(launcher::handed).transpose() {
        Ok(launcher) => launcher,
        Err(why) => return refused(format!("the launcher's socket could not be taken: {why}")),
      };
      let data_root = match places::data_root(data_root) {
        Ok(data_root) => data_root,
        Err(why) => return refused(why),
      };
      let control = match control.map_or_else(default_control, Ok) {
        Ok(control) => control,
        Err(why) => return refused(why),
      };
      let issuer_file = issuer_token_file.unwrap_or_else(|| data_root.join("tool-host/issuer-token"));
      let issuer = match kept_token(&issuer_file) {
        Ok(token) => token,
        Err(why) => {
          return refused(format!("the issuer token {} could not be kept: {why}", issuer_file.display()));
        }
      };
      let account = Account::of(&data_root);
      let console = match console.open(&data_root, &account) {
        Ok(console) => console,
        Err(why) => return refused(why),
      };
      let placed = Arc::new(placed(tools, &data_root, &control));
      let host = Arc::new(reach.host(placed, account));

      match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime.block_on(serve(
          (port, console),
          &data_root,
          (&control, issuer),
          Beats {
            sweep: Duration::from_millis(sweep_every_ms),
            schedule: Duration::from_millis(schedule_every_ms),
            settle: Duration::from_millis(settle_ms),
            wake: WakeTries {
              first_wait: Duration::from_millis(wake_retry_ms),
              span: Duration::from_millis(wake_try_ms),
            },
          },
          host,
          launcher,
        )),
        Err(why) => refused(why),
      }
    }
    Verb::Stand { serve } => match tokio::runtime::Builder::new_current_thread().enable_all().build() {
      Ok(runtime) => runtime
        .block_on(launcher::stand(serve))
        .unwrap_or_else(|why| refused(format!("the host could not be stood by: {why}"))),
      Err(why) => refused(why),
    },
    Verb::Call {
      namespace,
      tool,
      reach,
      data_root,
      tools,
    } => {
      let (data_root, control) =
        match places::data_root(data_root).and_then(|root| Ok((root, default_control()?))) {
          Ok(found) => found,
          Err(why) => return refused(why),
        };
      let placed = placed(tools, &data_root, &control);

      placed.reread();
      // The operator's own call of one tool, as the person at the machine: no account service judges it.
      call(&namespace, &tool, Arc::new(reach.host(Arc::new(placed), Account::default())))
    }
  }
}

// The control socket where `--control` names none: `bmo/mcp-host.sock` under the user's runtime directory.
fn default_control() -> Result<PathBuf, String> {
  places::runtime_dir().map(|dir| dir.join("bmo/mcp-host.sock"))
}

// The placed tools' catalogue: the folder named, where one is, and the data root's registry beside it, its sockets
// beside the control socket.
fn placed(tools: Option<PathBuf>, data_root: &Path, control: &Path) -> Placed {
  Placed::new(tools, sockets_beside(control)).registered(Registry::of(data_root))
}

// The control socket, bound where only the host's own user reaches it.
fn bind_control(socket: &Path) -> io::Result<UnixListener> {
  if let Some(dir) = socket.parent() {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
  }

  // A socket another host still answers on is that host's: taking its place would cut every session it serves off
  // their tools. Only a socket nothing answers on, one a host that ended left behind, is taken away.
  if std::os::unix::net::UnixStream::connect(socket).is_ok() {
    return Err(io::Error::new(
      io::ErrorKind::AddrInUse,
      format!("{}: another tool host answers on this socket", socket.display()),
    ));
  }

  match fs::remove_file(socket) {
    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
    _ => {}
  }

  let listener = UnixListener::bind(socket)?;

  fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;

  Ok(listener)
}

// Ends once the host is asked to stop. The signals are taken as this is called, so one that comes from then on is
// the host's to answer.
fn stop_asked() -> impl Future<Output = ()> {
  let signals = (signal(SignalKind::terminate()), signal(SignalKind::interrupt()));

  async move {
    let (Ok(mut term), Ok(mut interrupt)) = signals else {
      return std::future::pending().await;
    };

    tokio::select! {
      _ = term.recv() => {}
      _ = interrupt.recv() => {}
    }
  }
}

// What the host keeps ended at its stop, once nothing is left that uses it: each record's servers and shared helpers,
// each waited on as a revocation waits, and each external server's connection.
async fn end_what_is_kept(records: &Records, host: &Host) {
  let mut ending = JoinSet::new();
  let lapsed = records.prune();

  for session in records.standing().into_iter().map(|(_, session)| session).chain(lapsed) {
    ending.spawn(async move { session.kept.close().await });
  }

  for link in host.placed.externals.every() {
    ending.spawn(async move { link.end().await });
  }

  ending.join_all().await;
}

// How often a stopping host looks for the records another host took back.
const HEARD_EVERY: Duration = Duration::from_secs(1);

// How often the host sweeps its records and versions, reads its schedules, how long changes under the tools must
// have settled before it reads them again, and how an owed wake is tried.
#[derive(Clone, Copy)]
struct Beats {
  sweep: Duration,
  schedule: Duration,
  settle: Duration,
  wake: WakeTries,
}

// One listening socket answering its router until the host stops, then only the requests it holds.
fn road<L>(roads: &mut JoinSet<io::Result<()>>, host: &Arc<Host>, listener: L, router: Router)
where
  L: Listener,
  L::Addr: Debug,
{
  let listening = host.drain.counted(listener);
  let host = host.clone();

  roads.spawn(
    axum::serve(listening, router)
      .with_graceful_shutdown(async move { host.drain.stopping().await })
      .into_future(),
  );
}

// Ends once a stop is asked, by a signal or by the launcher shutting its end.
async fn asked_by(signalled: impl Future<Output = ()>, launcher: Option<&mut tokio::net::UnixStream>) {
  let shut = async {
    match launcher {
      Some(launcher) => launcher::closed(launcher).await,
      None => std::future::pending().await,
    }
  };

  tokio::select! {
    () = signalled => {}
    () = shut => {}
  }
}

// The host served: the tools face on the loopback port, the control socket at its path behind the issuer
// token, the tool sessions' tokens and the units' keys, and the console face on its own loopback port where
// it is opened.
async fn serve(
  (port, console): (u16, Option<Opened>),
  data_root: &Path,
  (control, issuer): (&Path, String),
  beats: Beats,
  host: Arc<Host>,
  launcher: Option<Socket>,
) -> ExitCode {
  let home = data_root.join("tool-host");
  let records = match Records::load(&home.join("sessions")) {
    Ok(records) => Arc::new(records),
    Err(why) => {
      return refused(format!("the session records in {} could not be read: {why}", home.display()));
    }
  };
  // Every held session kept issued before the first request, so its holder finds its token as the host answers.
  let held = home.join(held_sessions::HELD);

  for gone in held_sessions::keep(&held, &records) {
    gone.kept.close().await;
  }

  // The hosts stopped before this one read before any version is looked at, so none their calls use is taken away.
  let hosts = standing::folder_beside(control);
  let instance = host.drain.instance();

  host.earlier.read(&hosts, instance, &issuer).await;
  host.placed.others_stand(host.earlier.any());

  // The placed tools are read before the first request and watched for as long as the host serves.
  if let Err(why) = host.placed.watch(beats.settle) {
    return refused(format!("the placed tools could not be watched: {why}"));
  }

  // The host's own relations declared once the account service answers, and the rows of what is registered written.
  host.account.declare(data_root, host.clone());

  let tcp = match TcpListener::bind(("127.0.0.1", port)).await {
    Ok(listener) => listener,
    Err(why) => return refused(format!("127.0.0.1:{port} could not be bound: {why}")),
  };
  let unix = match bind_control(control) {
    Ok(listener) => listener,
    Err(why) => {
      return refused(format!("the control socket {} could not be bound: {why}", control.display()));
    }
  };
  let console = match console {
    Some(opened) => match TcpListener::bind(("127.0.0.1", opened.port)).await {
      Ok(listener) => Some((listener, opened.screen)),
      Err(why) => return refused(format!("127.0.0.1:{} could not be bound: {why}", opened.port)),
    },
    None => None,
  };
  // This host's own socket.
  let own = match standing::bind(&hosts, instance) {
    Ok(listener) => listener,
    Err(why) => {
      return refused(format!("the host's own socket in {} could not be bound: {why}", hosts.display()));
    }
  };
  let own_socket = standing::socket_of(&hosts, instance);

  let asked_to_stop = stop_asked();
  let mut launcher = match launcher.map(launcher::taken).transpose() {
    Ok(launcher) => launcher,
    Err(why) => return refused(format!("the launcher's socket could not be read: {why}")),
  };
  let bound = tcp.local_addr().map_or(port, |address| address.port());
  let screen_at = console
    .as_ref()
    .and_then(|(listener, _)| listener.local_addr().ok())
    .map_or_else(String::new, |address| format!(", console 127.0.0.1:{}", address.port()));

  println!("mcp-host listening on 127.0.0.1:{bound}, control {}{screen_at}", control.display());
  let _ = io::stdout().flush();

  let pruning = records.clone();
  let sweeping = host.clone();

  // Lapsed records dropped on every beat, and what each kept ended, so a session whose issuer never took its
  // record back holds what its tools keep no longer than one beat past its `expiresAt`; every held session kept
  // issued, so one revoked or declared afresh is issued within a beat; and every retired version nothing holds any
  // longer taken away.
  tokio::spawn(async move {
    loop {
      for gone in pruning.prune() {
        gone.kept.close().await;
      }
      // A stopping host issues nothing: the one serving keeps the held sessions, and two would issue them by turns.
      if !sweeping.drain.is_stopping() {
        for gone in held_sessions::keep(&held, &pruning) {
          gone.kept.close().await;
        }
      }
      sweeping.placed.sweep();
      tokio::time::sleep(beats.sweep).await;
    }
  });

  // A stopping host hears a session another host took back by its record's file.
  let taking_back = records.clone();
  let stopped = host.clone();

  tokio::spawn(async move {
    stopped.drain.stopping().await;

    loop {
      for gone in taking_back.taken_back() {
        gone.kept.close().await;
      }
      tokio::time::sleep(HEARD_EVERY).await;
    }
  });

  // The asynchronous calls kept settled before the first request: a call the previous host left running taken up
  // again or ended, and every wake still owed asked again.
  let calls = Arc::new(AsyncCalls::new(data_root.to_path_buf(), beats.wake));

  calls.settle(&host, &records);

  // Every schedule of the catalogue kept, those due called by the host itself.
  let schedules = Arc::new(Schedules::default());

  tokio::spawn(schedule::keep(host.clone(), schedules.clone(), beats.schedule));

  tokio::spawn(standing::keep(host.clone(), hosts, issuer.clone()));

  // Both roads answer each face: the address bound, and the machine's socket beside its port.
  let mut standings = Vec::new();
  let mut roads = JoinSet::new();
  let sessions = server::tools(records.clone(), host.clone(), calls.clone());

  for (listener, standing) in bmo_app_transport::beside(&tcp).into_iter().map(|bound| bound.into_parts()) {
    standings.push(standing);
    road(&mut roads, &host, listener, sessions.clone());
  }

  road(&mut roads, &host, tcp, sessions);

  if let Some((listener, screen)) = console {
    let face = server::console(records.clone(), host.clone(), schedules.clone(), calls.clone(), screen);

    for (beside, standing) in
      bmo_app_transport::beside(&listener).into_iter().map(|bound| bound.into_parts())
    {
      standings.push(standing);
      road(&mut roads, &host, beside, face.clone());
    }

    road(&mut roads, &host, listener, face);
  }

  let issuers =
    server::control(records.clone(), host.clone(), schedules.clone(), calls.clone(), issuer.clone());

  road(&mut roads, &host, unix, issuers);

  // Its own socket answers past the stop, until nothing is in hand.
  let (leave, left) = tokio::sync::oneshot::channel::<()>();
  let answering = server::own(records.clone(), host.clone(), schedules.clone(), calls.clone(), issuer);
  let owned = tokio::spawn(
    axum::serve(own, answering)
      .with_graceful_shutdown(async move {
        let _ = left.await;
      })
      .into_future(),
  );

  // The stop told everywhere it is waited for, and every event stream ended, so the control socket's serving lets
  // go of it. Every path goes before its listener closes, so a host started next never has its own socket taken
  // from under it.
  let stopping = host.clone();
  let control = control.to_path_buf();

  tokio::spawn(async move {
    asked_by(asked_to_stop, launcher.as_mut()).await;
    // Before a socket is given up, so no version the host started next uses is taken away from here.
    stopping.placed.keep_for_stop();
    drop(standings);
    let _ = fs::remove_file(control);
    stopping.drain.stop();
    stopping.placed.events.stop();
    stopping.drain.closed().await;
    eprintln!("mcp-host: stopping; every listening socket is given up");
    // Its end closed, the launcher ends and the next host starts.
    stopping.drain.handed_over().await;
    drop(launcher);
  });

  let mut served = Ok(());

  while let Some(ended) = roads.join_next().await {
    served = served.and(ended.map_err(io::Error::other).flatten());
  }

  // What the faces do not hold is waited on too, however long it takes: an asynchronous call, a scheduled one.
  host.drain.emptied().await;
  end_what_is_kept(&records, &host).await;

  // Left to answer what it was asked, a cancel of the last call among it.
  let _ = fs::remove_file(own_socket);
  let _ = leave.send(());
  let owned = owned.await.map_err(io::Error::other).flatten();

  match served.and(owned) {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => refused(why),
  }
}

fn call(namespace: &str, tool: &str, host: Arc<Host>) -> ExitCode {
  let mut said = String::new();

  if let Err(why) = io::stdin().read_to_string(&mut said) {
    return refused(why);
  }

  let asked: Asked = match serde_json::from_str(&said) {
    Ok(asked) => asked,
    Err(why) => return refused(format!("what was handed is not a session and its arguments: {why}")),
  };
  let session = asked.session.issued_at(now_ms());
  let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
    Ok(runtime) => runtime,
    Err(why) => return refused(why),
  };

  // The external servers' tools are listed first, as the running host lists them.
  runtime.block_on(host.placed.refresh());

  // The record's namespaces, capabilities and grants hold here as they hold for a session's call.
  let Some(entry) = host.find(&session, namespace, tool) else {
    return refused(format!("unknown tool `{tool}` in `{namespace}` for this session"));
  };
  let answered = runtime.block_on(async {
    let answer = host.answer(&entry, &session, asked.arguments).await;

    session.kept.close().await;
    answer
  });

  match answered {
    Ok(answer) => {
      println!("{answer}");
      ExitCode::SUCCESS
    }
    Err(why) => refused(why.message),
  }
}
