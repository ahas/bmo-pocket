//! `bmo-pocket`, which `bmo pocket <verb>` hands its registry words to (docs/api.md, 「The CLI」; docs/registry.md)
//! and which declares the `tool` nouns `bmo tool <verb>` hands its own: the host's catalogue listed, described and
//! called, and its site tools read. It also serves the harness plugin's MCP server on standard input and output
//! (docs/api.md, 「The harness plugin」). A verb writes what it did on standard output and why it refused on standard
//! error; it ends 0 where it did what was asked, 1 where it refused, and 2 where its words do not read.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bmo_pocket_client::{Pocket, default_socket};
use clap::{CommandFactory as _, Parser, Subcommand};
use mcp_host::install::{self, Put};
use mcp_host::registry::Registry;
use mcp_host::{command, places};

mod catalogue;

use catalogue::{CatalogueVerb, catalogue_verb};

#[derive(Parser)]
#[command(
  name = "bmo-pocket",
  about = "The tool host's registry and catalogue: put a tool, take one, list the registry, declare a screen-only app, list, describe and call a catalogue entry, read its site tools; and its harness plugin's MCP server."
)]
struct Cli {
  /// The data root whose `tool-host/` holds the registry and the issuer token.
  #[arg(long, env = "BMO_DATA_DIR", global = true)]
  data_root: Option<PathBuf>,
  /// The file the issuer token is kept in; `tool-host/issuer-token` under the data root by default.
  #[arg(long, global = true)]
  issuer_token_file: Option<PathBuf>,
  #[command(subcommand)]
  verb: Verb,
}

#[derive(Subcommand)]
enum Verb {
  /// Every noun this command declares, one a line.
  Nouns,
  #[command(flatten)]
  Rooted(Rooted),
  /// Says whether a stop of the running host would wait on any call: ends 0 where it would not, and 1 naming how many.
  Quiet,
  /// Serves the harness plugin's MCP server on standard input and output, under one tool session.
  Mcp {
    /// The control socket; `BMO_MCP_HOST_SOCKET`, or `bmo/mcp-host.sock` under the user's runtime directory.
    #[arg(long, env = "BMO_MCP_HOST_SOCKET")]
    socket: Option<PathBuf>,
    /// The tool session's token every call is made with.
    #[arg(long, env = "BMO_POCKET_TOKEN", hide_env_values = true)]
    token: String,
  },
  /// The relay the host hands a personal tool's call to: the call on standard input, relayed to the owner's runner,
  /// its answer on standard output, its errors and its exit code (docs/api.md, 「The runner」).
  #[command(hide = true)]
  Relay {
    /// What the host tells the relay of the call, as JSON: the owner, the tool, its version, its run words and the
    /// runner.
    request: String,
  },
}

/// The verbs that stand on the data root.
#[derive(Subcommand)]
enum Rooted {
  /// The host's catalogue: the entries listed, one described, one called, and the site tools read.
  #[command(arg_required_else_help = true)]
  Tool {
    #[command(subcommand)]
    noun: command::Noun,
  },
  /// Places a tool and registers it, or upgrades the tool registered under its name; with `--mcp`, registers an
  /// external MCP server by its registration file.
  Put {
    /// A local folder, a git address, or a bare tool name put from the source template.
    #[arg(required_unless_present = "mcp", conflicts_with = "mcp")]
    tool: Option<String>,
    /// An external MCP server's registration file, registered in place of a tool.
    #[arg(long, conflicts_with = "placed")]
    mcp: Option<PathBuf>,
    /// A capability or grant the tool may ask for; given again for each.
    #[arg(long)]
    allow: Vec<String>,
    /// The repository whose own tool this is.
    #[arg(long)]
    service: Option<String>,
    /// The folder is one a deployment already built: it is placed whole, its build not run.
    #[arg(long)]
    placed: bool,
    /// The source template a bare name is put from, `{repo}` in it standing for `bmo-<name>`.
    #[arg(long, env = "BMO_POCKET_SOURCE")]
    source: Option<String>,
    /// The account whose personal tool's description copy the folder holds, put in that owner's registry.
    #[arg(long, conflicts_with_all = ["mcp", "service", "placed"])]
    owner: Option<String>,
    /// The version an owner's personal tool is placed as, the name its owner's machine placed it under.
    #[arg(long, requires = "owner")]
    version: Option<String>,
    /// The key of the shared app a received personal tool belongs to.
    #[arg(long, requires = "owner")]
    app: Option<String>,
  },
  /// A company's catalogue of the personal apps its people share (docs/catalogue.md).
  #[command(arg_required_else_help = true)]
  Catalogue {
    #[command(subcommand)]
    verb: CatalogueVerb,
  },
  /// Takes the tool registered under the name out of the registry, or the owner's personal tool out of theirs.
  Take {
    name: String,
    /// The repository whose own tool it is, which alone takes a service's tool.
    #[arg(long)]
    service: Option<String>,
    /// The account whose personal tool it is, taken from that owner's registry.
    #[arg(long, conflicts_with = "service")]
    owner: Option<String>,
  },
  /// Declares a screen-only app's two settings on the delegation chain from a file holding its `[app]` table alone;
  /// places nothing in the registry.
  App {
    /// The declaration file: a TOML file holding the `[app]` table alone.
    file: PathBuf,
  },
  /// Takes an app's two settings away from the delegation chain, with every word and rule of them; places and
  /// removes nothing in the registry.
  AppRemove {
    /// The app's key, as its `[app]` table names it.
    key: String,
  },
  /// A built-in extension the platform's own service declares from the `bmo-extension.toml` in its repository
  /// (`docs/catalogue.md`, 「Built-in extensions」); the store lists what stands, and no install touches it.
  #[command(arg_required_else_help = true)]
  Extension {
    #[command(subcommand)]
    verb: ExtensionVerb,
  },
  /// Cancels one call the running host holds in hand, named by the id `quiet` shows.
  Cancel {
    id: String,
    /// Why, in a short line its caller is told.
    #[arg(long)]
    reason: Option<String>,
  },
  /// Every registered tool.
  List {
    /// The pointers as they stand, as JSON.
    #[arg(long)]
    json: bool,
    /// The account whose personal tools are listed, in place of the platform's.
    #[arg(long)]
    owner: Option<String>,
  },
}

#[derive(Subcommand)]
enum ExtensionVerb {
  /// Stands the service's built-in extension: its record written beside the catalogues and its app's two settings
  /// declared, offered and on where no link of the delegation chain says otherwise.
  Declare {
    /// The manifest file: `bmo-extension.toml`, beside the icon it names where it names one.
    file: PathBuf,
    /// The service declaring it, which the deployment names; the platform's own where left out.
    #[arg(long)]
    service: Option<String>,
  },
  /// Reads and checks a manifest, writing nothing and declaring nothing.
  Check {
    /// The manifest file.
    file: PathBuf,
    #[arg(long)]
    service: Option<String>,
  },
  /// Takes a built-in extension away, its app's two settings with it; a service's removal calls it.
  Withdraw {
    /// The service's `bmo-extension.toml`, which gives the extension's name.
    file: PathBuf,
  },
  /// Every built-in extension that stands, as a JSON array.
  List,
}

// What a verb answers in JSON, after what it said on the way.
fn answer(done: Result<serde_json::Value, String>, said: &[String]) -> ExitCode {
  for line in said {
    eprintln!("bmo-pocket: {line}");
  }

  match done {
    Ok(value) => {
      println!("{value}");
      ExitCode::SUCCESS
    }
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      ExitCode::FAILURE
    }
  }
}

// One personal tool's call relayed to its owner's runner, ending as the relay answers.
fn relay(request: &str) -> ExitCode {
  let request: mcp_host::relay::Request = match serde_json::from_str(request) {
    Ok(request) => request,
    Err(why) => {
      eprintln!("bmo-pocket relay: the request does not read: {why}");
      return ExitCode::from(2);
    }
  };
  let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
    Ok(runtime) => runtime,
    Err(why) => {
      eprintln!("bmo-pocket relay: {why}");
      return ExitCode::FAILURE;
    }
  };

  ExitCode::from(runtime.block_on(mcp_host::relay::relay(
    request,
    tokio::io::stdin(),
    tokio::io::stdout(),
    tokio::io::stderr(),
  )))
}

// The harness plugin's MCP server, served until the harness closes it.
fn mcp(socket: Option<PathBuf>, token: String) -> ExitCode {
  let socket = match socket.map_or_else(default_socket, Ok) {
    Ok(socket) => socket,
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      return ExitCode::FAILURE;
    }
  };
  let client = Pocket::at(socket, token);
  let served = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()
    .map_err(|why| why.to_string())
    .and_then(|runtime| runtime.block_on(bmo_pocket_plugin::serve_stdio(client)));

  match served {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      ExitCode::FAILURE
    }
  }
}

// One `tool` noun, run to its answer against the host the issuer token opens.
fn tool(noun: command::Noun, data_root: &Path, issuer_token_file: Option<&Path>) -> ExitCode {
  let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
    Ok(runtime) => runtime,
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      return ExitCode::FAILURE;
    }
  };

  match runtime.block_on(command::run(noun, data_root, issuer_token_file)) {
    Ok(answered) => {
      for line in answered.lines {
        println!("{line}");
      }

      for note in answered.notes {
        eprintln!("bmo-pocket: {note}");
      }

      if answered.failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
    }
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      ExitCode::FAILURE
    }
  }
}

// One call in hand cancelled on the running host.
fn cancel(data_root: &Path, issuer_token_file: Option<&Path>, id: &str, reason: Option<&str>) -> ExitCode {
  let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
    Ok(runtime) => runtime,
    Err(why) => return finish(Err(why.to_string()), &[]),
  };

  match runtime.block_on(command::cancel(data_root, issuer_token_file, id, reason)) {
    Ok(said) => finish(Ok(()), &[said]),
    Err(why) => finish(Err(why), &[]),
  }
}

// Whether a stop of the running host would wait on any call, said on standard output and by the exit. A data root
// that cannot be named leaves no host to read, so it is answered as one that cannot be read.
fn quiet(data_root: Result<PathBuf, String>, issuer_token_file: Option<&Path>) -> ExitCode {
  let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
    Ok(runtime) => runtime,
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      return ExitCode::FAILURE;
    }
  };
  let (quiet, said) = match data_root {
    Ok(data_root) => runtime.block_on(command::quiet(&data_root, issuer_token_file)),
    Err(why) => (true, format!("the tool host could not be read, so no call is waited on: {why}")),
  };

  println!("{said}");

  if quiet { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn finish(done: Result<(), String>, said: &[String]) -> ExitCode {
  for line in said {
    println!("{line}");
  }

  match done {
    Ok(()) => ExitCode::SUCCESS,
    Err(why) => {
      eprintln!("bmo-pocket: {why}");
      ExitCode::FAILURE
    }
  }
}

fn main() -> ExitCode {
  // The `tool` noun alone writes its usage, which names the four, on standard error and ends 2, as `tool --help`
  // writes it on standard output. Without this, clap answers a required subcommand's absence in its own words.
  let words: Vec<std::ffi::OsString> = std::env::args_os().collect();

  if words.len() == 2 && words[1] == "tool" {
    if let Err(why) = Cli::command().try_get_matches_from(["bmo-pocket", "tool", "--help"]) {
      eprint!("{why}");
    }

    return ExitCode::from(2);
  }

  let cli = Cli::parse();
  let issuer_token_file = cli.issuer_token_file.as_deref();

  match cli.verb {
    Verb::Nouns => {
      for noun in command::NOUNS {
        println!("{noun}");
      }

      ExitCode::SUCCESS
    }
    Verb::Quiet => quiet(places::data_root(cli.data_root), issuer_token_file),
    Verb::Mcp { socket, token } => mcp(socket, token),
    Verb::Relay { request } => relay(&request),
    Verb::Rooted(verb) => match places::data_root(cli.data_root) {
      Ok(data_root) => rooted(verb, &data_root, issuer_token_file),
      Err(why) => {
        eprintln!("bmo-pocket: {why}");
        ExitCode::FAILURE
      }
    },
  }
}

// A verb standing on the data root, run there.
fn rooted(verb: Rooted, data_root: &Path, issuer_token_file: Option<&Path>) -> ExitCode {
  match verb {
    Rooted::Catalogue { verb } => catalogue_verb(data_root, verb),
    Rooted::Tool { noun } => tool(noun, data_root, issuer_token_file),
    Rooted::Cancel { id, reason } => cancel(data_root, issuer_token_file, &id, reason.as_deref()),
    Rooted::Put {
      tool,
      mcp,
      allow,
      service,
      placed,
      source,
      owner,
      version,
      app,
    } => {
      if let Some(owner) = owner {
        let mut said = Vec::new();
        let folder = PathBuf::from(tool.unwrap_or_default());
        let done = install::put_owned(
          &Registry::of(data_root),
          &owner,
          &folder,
          (version.as_deref(), app.as_deref()),
          &mcp_host::chain::Chain::of(data_root),
          &mut said,
        );

        return finish(done, &said);
      }

      let asked = Put {
        tool: mcp.as_ref().map_or_else(|| tool.unwrap_or_default(), |file| file.display().to_string()),
        allow,
        service,
        placed,
        source,
        chain: mcp_host::chain::Chain::of(data_root),
      };
      let mut said = Vec::new();
      let registry = Registry::of(data_root);
      let done = match mcp {
        Some(_) => install::register_server(&registry, &asked, &mut said),
        None => install::put(&registry, &asked, &mut said),
      };

      finish(done, &said)
    }
    Rooted::Take {
      name,
      service,
      owner,
    } => {
      let mut said = Vec::new();
      let registry = Registry::of(data_root);
      let done = match owner {
        Some(owner) => install::take_owned(&registry, &owner, &name, &mut said),
        None => install::take(&registry, &name, service.as_deref(), &mut said),
      };

      finish(done, &said)
    }
    Rooted::App { file } => {
      let mut said = Vec::new();
      let chain = mcp_host::chain::Chain::of(data_root);
      let done = install::app(&file, &chain, &mut said);

      finish(done, &said)
    }
    Rooted::Extension { verb } => {
      let mut said = Vec::new();
      let chain = || mcp_host::chain::Chain::of(data_root);

      let done = match verb {
        ExtensionVerb::Declare { file, service } => {
          let service = service.unwrap_or_else(|| "bmo".to_owned());

          mcp_host::builtin::declare(data_root, &chain(), &file, &service, &mut said).and_then(|built| {
            serde_json::to_value(built).map_err(|why| format!("the record does not write: {why}"))
          })
        }
        ExtensionVerb::Check { file, service } => {
          let service = service.unwrap_or_else(|| "bmo".to_owned());

          mcp_host::builtin::read(&file, &service).and_then(|built| {
            serde_json::to_value(built).map_err(|why| format!("the record does not write: {why}"))
          })
        }
        ExtensionVerb::Withdraw { file } => mcp_host::builtin::name_of(&file).and_then(|name| {
          mcp_host::builtin::withdraw(data_root, &chain(), &name, &mut said)
            .map(|()| serde_json::json!({ "withdrawn": name }))
        }),
        ExtensionVerb::List => serde_json::to_value(mcp_host::builtin::list(data_root))
          .map_err(|why| format!("the records do not write: {why}")),
      };

      answer(done, &said)
    }
    Rooted::AppRemove { key } => {
      let mut said = Vec::new();
      let chain = mcp_host::chain::Chain::of(data_root);
      let done = install::app_remove(&key, &chain, &mut said);

      finish(done, &said)
    }
    Rooted::List { json, owner } => {
      let mut said = Vec::new();
      let registry = Registry::of(data_root);
      let done = match owner {
        Some(owner) => install::list_owned(&registry, &owner, json, &mut said),
        None => install::list(&registry, json, &mut said),
      };

      finish(done, &said)
    }
  }
}
