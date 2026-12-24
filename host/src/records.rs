//! The session records the host serves by (docs/mcp-host.md, 「The session record」): one file per
//! record, readable by the host's user alone and named by the SHA-256 of its token, read back at start so
//! a restart costs no session its tools. The token itself is never written down. Beside each record, in memory
//! alone, stands which servers of the tools face its clients reached (docs/api.md, 「A standing session」).

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::files;
use bmo_pocket_client::Connection;
use bmo_tool::Session;
use sha2::{Digest, Sha256};

pub struct Records {
  dir: PathBuf,
  held: RwLock<HashMap<String, Arc<Session>>>,
  /// By record, each server of the tools face its clients reached and when it was first answered.
  connected: RwLock<HashMap<String, BTreeMap<String, u64>>>,
}

/// What a record is known by outside the host — its file name — where its token must never be: the
/// SHA-256 of the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordId(pub String);

/// The SHA-256 of `bytes` in lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
  format!("{:x}", Sha256::digest(bytes))
}

/// What a request on the tools face marks a server reached by: the records, and the record the request was
/// authorised as.
#[derive(Clone)]
pub struct Reach {
  pub records: Arc<Records>,
  pub id: RecordId,
}

impl Reach {
  /// The server of this namespace, or the toolbook, reached under the record.
  pub fn mark(&self, namespace: &str) {
    self.records.connect(&self.id, namespace);
  }
}

/// The present moment, in epoch milliseconds, which a record's `expiresAt` is held to.
pub fn now_ms() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// What every token the host mints begins with, so the shared secret shapes find it by its prefix alone
/// (docs/mcp-host.md, 「Tokens」).
pub const TOKEN_PREFIX: &str = "sk-bmo-";

// A fresh token, as a record, the issuer or the console is known by: the prefix and 32 random bytes in
// lowercase hexadecimal.
fn fresh_token() -> String {
  let random: String = rand::random::<[u8; 32]>().iter().map(|byte| format!("{byte:02x}")).collect();

  format!("{TOKEN_PREFIX}{random}")
}

/// A token of the host's own kept in `file`, the issuer token or the console token (docs/mcp-host.md, 「Tokens」): read
/// where the file stands, and made, readable by the host's user alone, where it does not.
pub fn kept_token(file: &Path) -> io::Result<String> {
  match fs::read_to_string(file) {
    Ok(token) if !token.trim().is_empty() => return Ok(token.trim().to_owned()),
    Ok(_) => return Err(io::Error::other(format!("the token file {} is empty", file.display()))),
    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
    Err(_) => {}
  }

  if let Some(dir) = file.parent() {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
  }

  let token = fresh_token();
  let mut written = OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?;

  written.write_all(format!("{token}\n").as_bytes())?;
  written.sync_all()?;
  Ok(token)
}

impl Records {
  /// The records in `dir`, made where it is not. A file that is not a record is left where it is and
  /// named on standard error; a lapsed one is dropped.
  pub fn load(dir: &Path) -> io::Result<Self> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;

    let records = Self {
      dir: dir.to_owned(),
      held: RwLock::new(HashMap::new()),
      connected: RwLock::new(HashMap::new()),
    };
    let now = now_ms();

    for entry in fs::read_dir(dir)? {
      let path = entry?.path();
      let Some(hash) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".json"))
      else {
        continue;
      };

      match fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Session>(&text).ok())
      {
        Some(session) if session.lapsed(now) => {
          let _ = fs::remove_file(&path);
        }
        Some(session) => {
          records
            .held
            .write()
            .expect("the records' lock is never poisoned")
            .insert(hash.to_owned(), Arc::new(session));
        }
        None => eprintln!("mcp-host: {} is not a session record and is left as it stands", path.display()),
      }
    }

    Ok(records)
  }

  fn file(&self, hash: &str) -> PathBuf {
    self.dir.join(format!("{hash}.json"))
  }

  /// A record kept, and the fresh token it is known by from now on.
  pub fn issue(&self, session: Session) -> io::Result<String> {
    let token = fresh_token();
    let hash = sha256_hex(token.as_bytes());

    files::write_private(&self.file(&hash), &serde_json::to_vec(&session)?)?;
    self
      .held
      .write()
      .expect("the records' lock is never poisoned")
      .insert(hash, Arc::new(session));

    Ok(token)
  }

  /// A record taken back, and the session it held, whose kept values its taker ends; a token that names none
  /// is already taken back.
  pub fn revoke(&self, token: &str) -> io::Result<Option<Arc<Session>>> {
    let hash = sha256_hex(token.as_bytes());
    let gone = self.held.write().expect("the records' lock is never poisoned").remove(&hash);

    self.forget(&hash);

    match fs::remove_file(self.file(&hash)) {
      Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
      _ => Ok(gone),
    }
  }

  /// A record taken back by its id, where the id names one that stands, and the session it held.
  pub fn revoke_id(&self, id: &str) -> io::Result<Option<Arc<Session>>> {
    if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()) {
      return Ok(None);
    }

    let gone = self.held.write().expect("the records' lock is never poisoned").remove(id);

    if gone.is_none() {
      return Ok(None);
    }

    self.forget(id);

    match fs::remove_file(self.file(id)) {
      Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
      _ => Ok(gone),
    }
  }

  /// The record a token names and its id, where it names one that has not lapsed.
  pub fn get(&self, token: &str) -> Option<(RecordId, Arc<Session>)> {
    let hash = sha256_hex(token.as_bytes());
    let found = self.held.read().expect("the records' lock is never poisoned").get(&hash).cloned()?;

    if found.lapsed(now_ms()) {
      // A lapsed record's kept values end apart from the call that found it lapsed.
      if let Ok(Some(gone)) = self.revoke(token) {
        tokio::spawn(async move { gone.kept.close().await });
      }

      return None;
    }

    Some((RecordId(hash), found))
  }

  /// The session of the record this id names, where it stands and has not lapsed.
  pub fn by_id(&self, id: &str) -> Option<Arc<Session>> {
    let held = self.held.read().expect("the records' lock is never poisoned");

    held.get(id).filter(|session| !session.lapsed(now_ms())).cloned()
  }

  /// Every record that stands, none lapsed among them, in no order, each with the id it is known by.
  pub fn standing(&self) -> Vec<(RecordId, Arc<Session>)> {
    let now = now_ms();

    self
      .held
      .read()
      .expect("the records' lock is never poisoned")
      .iter()
      .filter(|(_, session)| !session.lapsed(now))
      .map(|(hash, session)| (RecordId(hash.clone()), session.clone()))
      .collect()
  }

  /// A server of the tools face the record's clients reached, kept with the moment it was first answered; a
  /// record no longer held keeps nothing.
  pub fn connect(&self, id: &RecordId, namespace: &str) {
    if !self.held.read().expect("the records' lock is never poisoned").contains_key(&id.0) {
      return;
    }

    let mut connected = self.connected.write().expect("the records' lock is never poisoned");

    connected
      .entry(id.0.clone())
      .or_default()
      .entry(namespace.to_owned())
      .or_insert_with(now_ms);
  }

  /// Each server of the tools face the record's clients reached, in order of namespace.
  pub fn connected(&self, id: &RecordId) -> Vec<Connection> {
    self
      .connected
      .read()
      .expect("the records' lock is never poisoned")
      .get(&id.0)
      .map(|servers| {
        servers
          .iter()
          .map(|(namespace, at)| Connection {
            namespace: namespace.clone(),
            at: *at,
          })
          .collect()
      })
      .unwrap_or_default()
  }

  /// Every record whose file is gone dropped, one another host of the same data root took back, with the sessions
  /// they held, whose kept values the caller ends. A file that cannot be looked for takes nothing back.
  pub fn taken_back(&self) -> Vec<Arc<Session>> {
    let gone: Vec<String> = self
      .held
      .read()
      .expect("the records' lock is never poisoned")
      .keys()
      .filter(|hash| matches!(self.file(hash).try_exists(), Ok(false)))
      .cloned()
      .collect();

    gone
      .into_iter()
      .filter_map(|hash| {
        let session = self.held.write().expect("the records' lock is never poisoned").remove(&hash);

        self.forget(&hash);
        session
      })
      .collect()
  }

  fn forget(&self, hash: &str) {
    self.connected.write().expect("the records' lock is never poisoned").remove(hash);
  }

  /// Every lapsed record dropped, so a collector that died leaves nothing standing, with the sessions they
  /// held, whose kept values the caller ends.
  pub fn prune(&self) -> Vec<Arc<Session>> {
    let now = now_ms();
    let lapsed_ones: Vec<String> = self
      .held
      .read()
      .expect("the records' lock is never poisoned")
      .iter()
      .filter(|(_, session)| session.lapsed(now))
      .map(|(hash, _)| hash.clone())
      .collect();
    let mut gone = Vec::new();

    for hash in lapsed_ones {
      let session = self.held.write().expect("the records' lock is never poisoned").remove(&hash);
      let _ = fs::remove_file(self.file(&hash));

      self.forget(&hash);

      if let Some(session) = session {
        gone.push(session);
      }
    }

    gone
  }
}
