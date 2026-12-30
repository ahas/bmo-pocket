//! One commit of a GitHub repository read as a source bundle, the one a ref stands on: a shallow partial
//! clone read object by object, so no file is written into a working tree and nothing of the repository runs.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::picture::{INTRODUCTION_RASTER_MOST, raster_path};
use super::{BUNDLE_MOST, Bundle, VOICE};

const FILES_MOST: usize = 500;
const FILE_MOST: usize = 512 * 1024;
const GIT_WAIT: Duration = Duration::from_secs(60);

/// A repository as read: its files, the commit they stand on and when that commit was made, in Unix seconds.
#[derive(Debug)]
pub struct Checkout {
  pub bundle: Bundle,
  pub commit: String,
  pub committed_at: u64,
}

/// Why a repository was not read: what it holds is refused by the rules, or git could not fetch or read it.
#[derive(Debug)]
pub enum Unread {
  Refused(String),
  Failed(String),
}

impl fmt::Display for Unread {
  fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
    match self {
      Unread::Refused(why) | Unread::Failed(why) => out.write_str(why),
    }
  }
}

/// `<base>/<owner>/<name>.git` read at `git_ref`, its default branch's head where none is named, cloned into a
/// folder under `scratch` that is gone again on return.
pub async fn read(
  base: &str,
  owner: &str,
  name: &str,
  git_ref: Option<&str>,
  scratch: &Path,
) -> Result<Checkout, Unread> {
  let address = address(base, owner, name)?;

  static CLONES: AtomicU64 = AtomicU64::new(0);
  let count = CLONES.fetch_add(1, Ordering::Relaxed);
  let folder = Staged(scratch.join(format!("{}-{count}", std::process::id())));

  std::fs::create_dir_all(&folder.0)
    .map_err(|why| Unread::Failed(format!("{}: {why}", folder.0.display())))?;
  cloned(&folder.0, &address, git_ref).await?;

  let head = git(&folder.0, &["rev-parse", "--verify", "-q", "HEAD^{commit}"], Vec::new())
    .await
    .map_err(|_| Unread::Refused("the repository holds no commit".to_owned()))?;
  let commit = String::from_utf8_lossy(&head).trim().to_owned();
  let stamp = git(&folder.0, &["show", "-s", "--format=%ct", "HEAD"], Vec::new()).await?;
  let committed_at = String::from_utf8_lossy(&stamp)
    .trim()
    .parse()
    .map_err(|_| Unread::Failed("git names no time of the commit".to_owned()))?;
  let mut bundle = files(&folder.0).await?;

  say_origin(&mut bundle.files, owner, name, &commit);
  Ok(Checkout {
    bundle,
    commit,
    committed_at,
  })
}

// Where the repository is cloned from, refused where a name or the base would read as an option of git's.
fn address(base: &str, owner: &str, name: &str) -> Result<String, Unread> {
  if base.is_empty() || base.starts_with('-') || !word(owner) || !word(name) {
    return Err(Unread::Refused(format!("{owner}/{name} names no repository")));
  }

  Ok(format!("{}/{owner}/{name}.git", base.trim_end_matches('/')))
}

// The one commit asked brought into the folder, its large files left out.
async fn cloned(folder: &Path, address: &str, git_ref: Option<&str>) -> Result<(), Unread> {
  let filter = format!("--filter=blob:limit={}", INTRODUCTION_RASTER_MOST + 1);
  let mut clone = vec!["clone", "-q", "--bare", "--depth", "1", "--no-tags", "--single-branch", &filter];

  match git_ref {
    // A commit is no branch a clone can name, so it alone is fetched.
    Some(commit) if is_commit(commit) => {
      git(folder, &["init", "-q", "--bare"], Vec::new()).await?;
      git(folder, &["remote", "add", "--", "origin", address], Vec::new()).await?;

      let fetch = ["fetch", "-q", "--depth", "1", &filter, "origin", commit];

      git(folder, &fetch, Vec::new()).await?;
      git(folder, &["update-ref", "--no-deref", "HEAD", "FETCH_HEAD^{commit}"], Vec::new()).await?;
    }
    named => {
      if let Some(branch) = named {
        clone.extend(["--branch", branch]);
      }

      clone.extend(["--", address, "."]);
      git(folder, &clone, Vec::new()).await?;
    }
  }

  Ok(())
}

/// Whether a ref names a commit rather than a tag or a branch.
pub(super) fn is_commit(one: &str) -> bool {
  (7..=40).contains(&one.len()) && one.chars().all(|c| c.is_ascii_hexdigit())
}

/// What the repository's ref stands on now, without its files: a branch, else a tag, an annotated one by the commit
/// it stands on, which is what files are read at.
pub(super) async fn looked(
  base: &str,
  owner: &str,
  name: &str,
  git_ref: Option<&str>,
  scratch: &Path,
) -> Result<String, Unread> {
  let address = address(base, owner, name)?;
  let wanted = git_ref.unwrap_or("HEAD");
  // git matches a pattern against the end of a ref's name, so the ref asked is picked out by its whole name.
  let peeled = format!("{wanted}^{{}}");

  std::fs::create_dir_all(scratch)
    .map_err(|why| Unread::Failed(format!("{}: {why}", scratch.display())))?;

  let asked = ["ls-remote", "--", &address, wanted, &peeled];
  let said = git(scratch, &asked, Vec::new()).await?;
  let said = String::from_utf8_lossy(&said);
  let names = match wanted {
    "HEAD" => vec!["HEAD".to_owned()],
    wanted => vec![
      format!("refs/heads/{wanted}"),
      format!("refs/tags/{peeled}"),
      format!("refs/tags/{wanted}"),
      wanted.to_owned(),
    ],
  };
  let answered: Vec<(&str, &str)> = said.lines().filter_map(|line| line.split_once('\t')).collect();

  names
    .iter()
    .find_map(|name| answered.iter().find(|(_, held)| held == name))
    .map(|(commit, _)| *commit)
    .filter(|commit| is_commit(commit))
    .map(str::to_owned)
    .ok_or_else(|| Unread::Failed(format!("{owner}/{name} answers no commit of {wanted}")))
}

pub(super) fn word(one: &str) -> bool {
  !one.is_empty()
    && !one.starts_with('-')
    && !matches!(one, "." | "..")
    && one.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

struct Staged(PathBuf);

impl Drop for Staged {
  fn drop(&mut self) {
    let _ = std::fs::remove_dir_all(&self.0);
  }
}

// One git word, run in the staged repository, its whole process group ended where it outlasts its time.
async fn git(folder: &Path, words: &[&str], input: Vec<u8>) -> Result<Vec<u8>, Unread> {
  let verb = words.first().copied().unwrap_or_default();
  let failed = |why: std::io::Error| Unread::Failed(format!("git {verb}: {why}"));
  let mut child = tokio::process::Command::new("git")
    .args(["-c", "credential.helper="])
    .args(words)
    .current_dir(folder)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_NO_LAZY_FETCH", "1")
    .env("GIT_LFS_SKIP_SMUDGE", "1")
    .env_remove("GIT_ASKPASS")
    .env_remove("SSH_ASKPASS")
    .env_remove("GITHUB_TOKEN")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .process_group(0)
    .kill_on_drop(true)
    .spawn()
    .map_err(failed)?;
  let group = child.id().and_then(|id| libc::pid_t::try_from(id).ok());
  let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
  // Fed while the output is read, so neither pipe fills with no one at its other end.
  let ran = async {
    let feed = async {
      match stdin {
        Some(mut stdin) => stdin.write_all(&input).await,
        None => Ok(()),
      }
    };
    let (fed, said, why, status) = tokio::join!(feed, drained(stdout), drained(stderr), child.wait());

    Ok::<_, std::io::Error>((fed, said?, why?, status?))
  };
  let Ok(ran) = tokio::time::timeout(GIT_WAIT, ran).await else {
    if let Some(group) = group {
      // SAFETY: `killpg` only sends a signal; a group already gone is answered with an error, ignored here.
      unsafe {
        libc::killpg(group, libc::SIGKILL);
      }
    }

    return Err(Unread::Failed(format!("git {verb} took more than {} seconds", GIT_WAIT.as_secs())));
  };
  let (fed, said, why, status) = ran.map_err(failed)?;

  if !status.success() {
    return Err(Unread::Failed(format!("git {verb}: {}", String::from_utf8_lossy(&why).trim())));
  }

  fed.map_err(failed)?;
  Ok(said)
}

async fn drained(pipe: Option<impl tokio::io::AsyncRead + Unpin>) -> std::io::Result<Vec<u8>> {
  let mut all = Vec::new();

  if let Some(mut pipe) = pipe {
    pipe.read_to_end(&mut all).await?;
  }

  Ok(all)
}

struct Entry {
  path: String,
  object: String,
}

// The blobs of the commit's tree; a link and a submodule are nothing of an item.
async fn entries(folder: &Path) -> Result<Vec<Entry>, Unread> {
  let listed = git(folder, &["ls-tree", "-r", "-z", "--full-tree", "HEAD"], Vec::new()).await?;
  let mut entries = Vec::new();

  // Each entry is `<mode> <type> <object>\t<path>`.
  for entry in listed.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
    let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else {
      continue;
    };
    let said = String::from_utf8_lossy(&entry[..tab]);
    let mut words = said.split(' ');
    let (Some(mode), Some("blob"), Some(object)) = (words.next(), words.next(), words.next()) else {
      continue;
    };

    if mode == "120000" {
      continue;
    }

    let path = String::from_utf8_lossy(&entry[tab + 1..]).replace('\\', "/");

    if path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
      return Err(Unread::Refused(format!("{path} is no path of a bundle")));
    }

    if !path.split('/').any(|part| part == ".git") {
      entries.push(Entry {
        path,
        object: object.to_owned(),
      });
    }
  }

  Ok(entries)
}

// The size of each object the clone holds. One the filter left out is never asked for, so nothing fetches it.
async fn sizes(folder: &Path, entries: &[Entry]) -> Result<HashMap<String, usize>, Unread> {
  let listed = git(folder, &["rev-list", "--objects", "--missing=print", "HEAD"], Vec::new()).await?;
  let listed = String::from_utf8_lossy(&listed);
  let missing: BTreeSet<&str> = listed.lines().filter_map(|line| line.strip_prefix('?')).collect();
  let asked: String = entries
    .iter()
    .filter(|entry| !missing.contains(entry.object.as_str()))
    .map(|entry| format!("{}\n", entry.object))
    .collect();
  let said =
    git(folder, &["cat-file", "--batch-check=%(objectname) %(objectsize)"], asked.into_bytes()).await?;

  Ok(
    String::from_utf8_lossy(&said)
      .lines()
      .filter_map(|line| line.split_once(' '))
      .filter_map(|(object, size)| Some((object.to_owned(), size.parse().ok()?)))
      .collect(),
  )
}

// The most bytes the file at `path` may hold and be taken in.
fn most(path: &str) -> usize {
  if raster_path(path) { INTRODUCTION_RASTER_MOST } else { FILE_MOST }
}

// The bundle's files: every text file by its path and every PNG or JPEG among its pictures, other binaries left out.
// A file past the size one may hold is never taken in, and stands only where a voice names it, since its receiver
// fetches it from the repository itself.
async fn files(folder: &Path) -> Result<Bundle, Unread> {
  let entries = entries(folder).await?;
  let sizes = sizes(folder, &entries).await?;
  let mut large = Vec::new();
  let mut taken = Vec::new();
  let mut bytes = 0;

  for entry in entries {
    match sizes.get(&entry.object) {
      Some(&size) if size <= most(&entry.path) => {
        bytes += size;
        taken.push(entry);
      }
      _ => large.push(entry.path),
    }
  }

  if bytes > BUNDLE_MOST {
    return Err(Unread::Refused(format!("the repository holds more than {BUNDLE_MOST} bytes")));
  }

  let asked: String = taken.iter().map(|entry| format!("{}\n", entry.object)).collect();
  let said = git(folder, &["cat-file", "--batch"], asked.into_bytes()).await?;
  let mut rest = said.as_slice();
  let mut files = BTreeMap::new();
  let mut pictures = BTreeMap::new();

  // Each answer is `<object> blob <size>`, a line break, the content and a line break.
  for entry in taken {
    let size = sizes[&entry.object];
    let content = rest
      .iter()
      .position(|byte| *byte == b'\n')
      .and_then(|end| rest.get(end + 1..))
      .filter(|content| content.len() > size)
      .ok_or_else(|| Unread::Failed("git cat-file answered short".to_owned()))?;

    if raster_path(&entry.path) {
      pictures.insert(entry.path, STANDARD.encode(&content[..size]));
    } else if let Ok(text) = std::str::from_utf8(&content[..size]) {
      if files.len() >= FILES_MOST {
        return Err(Unread::Refused(format!("the repository holds more than {FILES_MOST} files")));
      }

      files.insert(entry.path, text.to_owned());
    }

    rest = &content[size + 1..];
  }

  let named = voice_paths(&files);

  match large.iter().find(|path| !named.contains(*path)) {
    Some(path) if raster_path(path) => Err(Unread::Refused(format!(
      "picture-too-large: {path} holds more than {INTRODUCTION_RASTER_MOST} bytes"
    ))),
    Some(path) => Err(Unread::Refused(format!(
      "{path} is past the {FILE_MOST} bytes one file of an item may hold"
    ))),
    None => Ok(Bundle {
      files,
      pictures: Some(pictures),
    }),
  }
}

// The `voice.toml` of each voice item: the bundle's own, or one in a folder of `voices/`.
fn voice_file(path: &str) -> bool {
  matches!(path.split('/').collect::<Vec<_>>().as_slice(), [VOICE] | ["voices", _, VOICE])
}

fn voice_paths(files: &BTreeMap<String, String>) -> BTreeSet<String> {
  files
    .iter()
    .filter(|(path, _)| voice_file(path))
    .filter_map(|(_, text)| text.parse::<toml::Table>().ok())
    .flat_map(|table| table.get("file").and_then(toml::Value::as_array).cloned().unwrap_or_default())
    .filter_map(|file| file.get("path")?.as_str().map(str::to_owned))
    .collect()
}

// Each `voice.toml` naming no origin told that its files are those of the commit read.
fn say_origin(files: &mut BTreeMap<String, String>, owner: &str, name: &str, commit: &str) {
  for (path, text) in files.iter_mut() {
    if voice_file(path) && text.parse::<toml::Table>().is_ok_and(|table| !table.contains_key("origin")) {
      text.push_str(&format!(
        "\n[origin]\nrepository = \"https://github.com/{owner}/{name}\"\ncommit = \"{commit}\"\n"
      ));
    }
  }
}
