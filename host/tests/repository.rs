//! A repository read as a source bundle: links and submodules left out, PNG and JPEG files taken as its pictures, a
//! file past the size one may hold refused unless a voice names it, whether or not the server keeps to the clone's
//! filter.

use std::fs;
use std::path::Path;
use std::process::Command;

use mcp_host::catalogue::repository::{Unread, read};

fn git(folder: &Path, words: &[&str]) {
  let ran = Command::new("git")
    .args(["-c", "user.name=tester", "-c", "user.email=tester", "-c", "commit.gpgsign=false"])
    .args(words)
    .current_dir(folder)
    .status()
    .unwrap();

  assert!(ran.success(), "git {words:?}");
}

// A bare repository `<root>/maker/<name>.git` holding one commit of the files given, a link and a submodule.
fn published(root: &Path, name: &str, files: &[(&str, &[u8])], filters: bool) {
  let work = root.join(format!("{name}-work"));

  fs::create_dir_all(&work).unwrap();
  git(&work, &["init", "-q", "-b", "main"]);

  for (path, content) in files {
    let file = work.join(path);

    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
  }

  std::os::unix::fs::symlink("/etc/hostname", work.join("link.md")).unwrap();
  git(&work, &["add", "-A"]);
  git(
    &work,
    &["update-index", "--add", "--cacheinfo", &format!("160000,{},module", "1".repeat(40))],
  );
  git(&work, &["commit", "-q", "-m", "one"]);

  let bare = root.join("maker").join(format!("{name}.git"));

  git(&work, &["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);

  if filters {
    git(&bare, &["config", "uploadpack.allowFilter", "true"]);
  }
}

#[tokio::test]
async fn a_repository_reads_as_its_text_files_alone() {
  let dir = tempfile::tempdir().unwrap();
  let scratch = dir.path().join("scratch");
  let base = format!("file://{}", dir.path().display());

  published(
    dir.path(),
    "notes",
    &[("SKILL.md", b"notes\n"), ("reference/a.md", b"a\n"), ("logo.bin", &[0, 159, 146])],
    true,
  );

  let read = read(&base, "maker", "notes", None, &scratch).await.unwrap();

  assert_eq!(read.bundle.files.keys().collect::<Vec<_>>(), ["SKILL.md", "reference/a.md"]);
  assert_eq!(read.bundle.files["reference/a.md"], "a\n");
  assert_eq!(read.commit.len(), 40);
  assert!(read.committed_at > 0);
  assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0, "the clone is taken away");
}

#[tokio::test]
async fn a_large_file_stands_only_where_a_voice_names_it() {
  let dir = tempfile::tempdir().unwrap();
  let scratch = dir.path().join("scratch");
  let base = format!("file://{}", dir.path().display());
  let large = vec![b'a'; 512 * 1024 + 1];
  let voice: &[u8] = b"[[file]]\npath = \"model.bin\"\n";

  for (name, filters) in [("filtered", true), ("unfiltered", false)] {
    published(dir.path(), name, &[("voice.toml", voice), ("other.bin", &large)], filters);

    let Err(Unread::Refused(why)) = read(&base, "maker", name, None, &scratch).await else {
      panic!("{name}: a file no voice names is refused");
    };

    assert!(why.starts_with("other.bin is past"), "{why}");
  }

  published(dir.path(), "voice", &[("voice.toml", voice), ("model.bin", &large)], true);

  let read_voice = read(&base, "maker", "voice", None, &scratch).await.unwrap();
  let file = &read_voice.bundle.files["voice.toml"];

  assert!(!read_voice.bundle.files.contains_key("model.bin"));
  assert!(file.contains("repository = \"https://github.com/maker/voice\""), "{file}");
  assert!(file.contains(&read_voice.commit));
  assert!(matches!(read(&base, "maker", "absent", None, &scratch).await, Err(Unread::Failed(_))));
}

#[tokio::test]
async fn a_picture_is_taken_in_up_to_its_own_size() {
  let dir = tempfile::tempdir().unwrap();
  let scratch = dir.path().join("scratch");
  let base = format!("file://{}", dir.path().display());
  let picture = vec![0x89; 1024 * 1024];
  let huge = vec![0x89; 3 * 1024 * 1024];
  let text = vec![b'a'; 1024 * 1024];

  published(dir.path(), "shown", &[("SKILL.md", b"notes\n"), ("art/Cover.PNG", &picture)], true);

  let shown = read(&base, "maker", "shown", None, &scratch).await.unwrap().bundle;

  assert_eq!(shown.files.keys().collect::<Vec<_>>(), ["SKILL.md"]);
  assert_eq!(shown.pictures.unwrap().keys().collect::<Vec<_>>(), ["art/Cover.PNG"]);

  for (name, file, content, filters, refusal) in [
    ("huge", "cover.png", &huge, true, "picture-too-large: cover.png"),
    ("sent-whole", "cover.jpg", &huge, false, "picture-too-large: cover.jpg"),
    ("wordy", "long.md", &text, true, "long.md is past"),
  ] {
    published(dir.path(), name, &[(file, content)], filters);

    let Err(Unread::Refused(why)) = read(&base, "maker", name, None, &scratch).await else {
      panic!("{name}: a file past its size is refused");
    };

    assert!(why.starts_with(refusal), "{why}");
  }
}
