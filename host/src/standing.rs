//! The hosts sharing one control socket's folder (docs/mcp-host.md, 「The host's stop」): each stands a socket of its
//! own there while it has a call in hand, and the one serving reads the others', the hosts that stopped before it,
//! to list and cancel the calls they are still ending.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bmo_pocket_client::{CallInHand, Failure, Pocket};
use futures_util::future::join_all;
use http::{Method, StatusCode};
use tokio::net::UnixListener;

use crate::handler::Host;

// How often the serving host reads the others, and how long one of them may take to answer.
const EVERY: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(2);

/// Where the hosts' own sockets stand, beside the control socket.
pub fn folder_beside(control: &Path) -> PathBuf {
  control.parent().map_or_else(|| PathBuf::from("hosts"), |dir| dir.join("hosts"))
}

/// Where the host of this instance stands its own socket.
pub fn socket_of(folder: &Path, instance: &str) -> PathBuf {
  folder.join(format!("{instance}.sock"))
}

/// A host's own socket bound, where only the host's own user reaches it.
pub fn bind(folder: &Path, instance: &str) -> io::Result<UnixListener> {
  fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;

  let socket = socket_of(folder, instance);
  let listener = UnixListener::bind(&socket)?;

  fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;

  Ok(listener)
}

// One other host as last heard: how it is asked, the calls it named, and whether the last asking failed.
struct Seen {
  client: Pocket,
  calls: Vec<CallInHand>,
  failing: bool,
}

// What one asking of another host came to.
enum Heard {
  Calls(Vec<CallInHand>),
  Gone,
  Unread(String),
}

/// The other hosts standing in the folder, by instance, as the serving host last read them.
#[derive(Default)]
pub struct Earlier {
  seen: Mutex<BTreeMap<String, Seen>>,
}

impl Earlier {
  /// Every other host's socket read once: its calls remembered, and a socket nothing answers on, one a host that
  /// ended left behind, taken away. A host that answers what does not read keeps what it last named.
  pub async fn read(&self, folder: &Path, own: &str, issuer: &str) {
    let standing = instances(folder, own);
    let heard = join_all(standing.into_iter().map(|instance| async move {
      let client = Pocket::at(socket_of(folder, &instance), issuer);
      let heard = hear(&client).await;

      (instance, client, heard)
    }))
    .await;
    let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
    let mut before = std::mem::take(&mut *seen);

    for (instance, client, heard) in heard {
      let last = before.remove(&instance);
      let now = match heard {
        Heard::Calls(calls) => Seen {
          client,
          calls,
          failing: false,
        },
        Heard::Gone => {
          let _ = fs::remove_file(client.socket());
          continue;
        }
        Heard::Unread(why) => {
          if !last.as_ref().is_some_and(|last| last.failing) {
            eprintln!("mcp-host: the stopping host {instance} could not be read: {why}");
          }

          Seen {
            client,
            calls: last.map(|last| last.calls).unwrap_or_default(),
            failing: true,
          }
        }
      };

      seen.insert(instance, now);
    }
  }

  /// Whether another host stands, whatever it names.
  pub fn any(&self) -> bool {
    !self.seen.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
  }

  /// Whether the host of this instance stands.
  pub fn stands(&self, instance: &str) -> bool {
    self.seen.lock().unwrap_or_else(PoisonError::into_inner).contains_key(instance)
  }

  /// The asynchronous call of this id cancelled by the host of `instance`, which owns it; nothing where that host
  /// stands no more.
  pub async fn cancel_use(&self, instance: &str, id: &str, reason: Option<&str>) -> Result<(), String> {
    let client = {
      let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);

      seen.get(instance).map(|one| one.client.clone())
    };
    let Some(client) = client else {
      return Ok(());
    };
    let asked = serde_json::json!({ "reason": reason });
    let path = format!("/uses/{id}/cancel");
    let unreached = |why: String| format!("the stopping host holding call {id} did not cancel it: {why}");

    match tokio::time::timeout(PATIENCE, client.ask(Method::POST, &path, Some(&asked))).await {
      Ok(Ok(reply)) if matches!(reply.status, StatusCode::OK | StatusCode::NOT_FOUND) => Ok(()),
      Ok(Ok(reply)) => Err(unreached(format!("it answered {}", reply.status))),
      Ok(Err(Failure::Unreachable(why))) if ended(&why) => Ok(()),
      Ok(Err(why)) => Err(unreached(why.to_string())),
      Err(_) => Err(unreached("it did not answer in time".to_owned())),
    }
  }

  /// Every call the other hosts last named.
  pub fn in_hand(&self) -> Vec<CallInHand> {
    let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);

    seen.values().flat_map(|one| one.calls.iter().cloned()).collect()
  }

  /// The call of this id let go by the host holding it, as that host named it; none where no other host holds it.
  pub async fn cancel(&self, id: &str, reason: Option<&str>) -> Result<Option<CallInHand>, String> {
    let Some((instance, _)) = id.rsplit_once('-') else {
      return Ok(None);
    };
    let client = {
      let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);

      seen.get(instance).map(|one| one.client.clone())
    };
    let Some(client) = client else {
      return Ok(None);
    };
    let unreached = |why: String| format!("the stopping host holding call {id} did not cancel it: {why}");

    match tokio::time::timeout(PATIENCE, client.cancel_call(id, reason)).await {
      Ok(Ok(call)) => {
        if let Some(one) = self.seen.lock().unwrap_or_else(PoisonError::into_inner).get_mut(instance) {
          one.calls.retain(|held| held.id != id);
        }

        Ok(Some(call))
      }
      Ok(Err(Failure::Refused {
        status: StatusCode::NOT_FOUND,
        ..
      })) => Ok(None),
      Ok(Err(Failure::Unreachable(why))) if ended(&why) => Ok(None),
      Ok(Err(why)) => Err(unreached(why.to_string())),
      Err(_) => Err(unreached("it did not answer in time".to_owned())),
    }
  }
}

/// The other hosts read every second until this host stops: only the serving host looks after them.
pub async fn keep(host: Arc<Host>, folder: PathBuf, issuer: String) {
  loop {
    tokio::select! {
      () = host.drain.stopping() => break,
      () = tokio::time::sleep(EVERY) => {}
    }

    host.earlier.read(&folder, host.drain.instance(), &issuer).await;
    host.placed.others_stand(host.earlier.any());
  }
}

// The instances with a socket in the folder, but for this host's own.
fn instances(folder: &Path, own: &str) -> Vec<String> {
  fs::read_dir(folder)
    .into_iter()
    .flatten()
    .filter_map(Result::ok)
    .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".sock").map(str::to_owned))
    .filter(|instance| instance != own)
    .collect()
}

// Whether a socket that could not be reached says its host has ended.
fn ended(why: &io::Error) -> bool {
  matches!(why.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound)
}

async fn hear(client: &Pocket) -> Heard {
  match tokio::time::timeout(PATIENCE, client.ask(Method::GET, "/calls", None)).await {
    Ok(Ok(reply)) if reply.status == StatusCode::OK => match serde_json::from_slice(&reply.body) {
      Ok(calls) => Heard::Calls(calls),
      Err(why) => Heard::Unread(why.to_string()),
    },
    Ok(Ok(reply)) => Heard::Unread(format!("it answered {}", reply.status)),
    Ok(Err(Failure::Unreachable(why))) if ended(&why) => Heard::Gone,
    Ok(Err(why)) => Heard::Unread(why.to_string()),
    Err(_) => Heard::Unread("it did not answer in time".to_owned()),
  }
}
