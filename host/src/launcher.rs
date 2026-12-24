//! The launcher a unit's main process is (docs/mcp-host.md, 「The host's stop」): `mcp-host stand` runs `serve` as
//! its child and holds one end of a socket pair, the other being that host's standard input. Its end shut, by a stop
//! asked of it or by its death, stops the host; the host closes its own end once it has handed everything over, so
//! the launcher ends while the host still answers what it holds.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream as Socket;
use std::process::{Command, ExitCode};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::signal::unix::{SignalKind, signal};

/// The flag `serve` is started with where a launcher holds the other end of its standard input.
pub const UNDER: &str = "--under-launcher";

/// The host started with these words of `serve` and stood by until a stop is asked and it has handed over, which
/// ends in success; a host that closes its end unasked has died, which ends in failure.
pub async fn stand(serve: Vec<OsString>) -> io::Result<ExitCode> {
  let mut terminate = signal(SignalKind::terminate())?;
  let mut interrupt = signal(SignalKind::interrupt())?;
  let (ours, theirs) = Socket::pair()?;

  // The command is dropped with this statement, and with it this process's hold on the host's end.
  Command::new(std::env::current_exe()?)
    .args(["serve", UNDER])
    .args(serve)
    .stdin(OwnedFd::from(theirs))
    .spawn()?;

  let mut host = taken(ours)?;

  tokio::select! {
    _ = terminate.recv() => {}
    _ = interrupt.recv() => {}
    () = closed(&mut host) => {
      eprintln!("mcp-host: the host ended with no stop asked of it");
      return Ok(ExitCode::FAILURE);
    }
  }

  host.shutdown().await?;
  closed(&mut host).await;
  Ok(ExitCode::SUCCESS)
}

/// The launcher's socket a host started under one was handed as its standard input, moved to a descriptor no child
/// inherits, with `/dev/null` left in its place. Taken before anything else is started.
pub fn handed() -> io::Result<Socket> {
  let kept = io::stdin().as_fd().try_clone_to_owned()?;
  let null = File::open("/dev/null")?;

  // SAFETY: both descriptors are open, and standard input is replaced, never closed.
  if unsafe { libc::dup2(null.as_raw_fd(), libc::STDIN_FILENO) } < 0 {
    return Err(io::Error::last_os_error());
  }

  Ok(Socket::from(kept))
}

/// The socket as the runtime reads it.
pub fn taken(socket: Socket) -> io::Result<UnixStream> {
  socket.set_nonblocking(true)?;
  UnixStream::from_std(socket)
}

/// Ends once the other end writes no more: neither side ever sends a byte.
pub async fn closed(socket: &mut UnixStream) {
  let _ = socket.read(&mut [0]).await;
}
