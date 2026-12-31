//! `bmo-pocket catalogue index` (docs/catalogue.md, 「The public index」).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use mcp_host::catalogue::index::Github;
use mcp_host::catalogue::public;

use super::answer;

#[derive(Subcommand)]
pub(super) enum CatalogueVerb {
  /// Builds a public index of the repositories carrying a topic (docs/catalogue.md, 「The public index」), asking
  /// GitHub with `GITHUB_TOKEN` where it is set.
  Index {
    /// The list's `index.toml`.
    #[arg(long)]
    config: PathBuf,
    /// The state file, kept from one run to the next.
    #[arg(long)]
    state: PathBuf,
    /// The folder `index.json` is written into.
    #[arg(long)]
    out: PathBuf,
    /// The list's own repository, `<owner>/<name>`.
    #[arg(long, env = "GITHUB_REPOSITORY")]
    repository: String,
    /// GitHub's API.
    #[arg(long, default_value = "https://api.github.com")]
    api: String,
    /// The address repositories are cloned from.
    #[arg(long, default_value = "https://github.com")]
    git: String,
  },
}

// The verb run: what it kept printed as JSON, or why it refused.
pub(super) fn catalogue_verb(verb: CatalogueVerb) -> ExitCode {
  let mut said = Vec::new();
  let CatalogueVerb::Index {
    config,
    state,
    out,
    repository,
    api,
    git,
  } = verb;
  let done = build_index(&config, &state, &out, &repository, &api, &git, &mut said)
    .map(|()| serde_json::json!({ "index": out.join("index.json") }));

  answer(done, &said)
}

fn build_index(
  config: &Path,
  state: &Path,
  out: &Path,
  repository: &str,
  api: &str,
  git: &str,
  said: &mut Vec<String>,
) -> Result<(), String> {
  let token = std::env::var("GITHUB_TOKEN").ok().filter(|token| !token.is_empty());
  let github = Github::new(api, token)?;
  let run = public::Run {
    config,
    state,
    out,
    repository,
    github: &github,
    git,
    now: chrono::Utc::now(),
  };
  let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_all()
    .build()
    .map_err(|why| why.to_string())?;

  runtime.block_on(public::build(&run, said))
}
