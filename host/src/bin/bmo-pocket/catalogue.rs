//! The verbs of `bmo-pocket catalogue` (docs/catalogue.md).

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
  /// Shares a version of a maker's item, its kind read off the bundle, declaring its two settings on the delegation
  /// chain.
  Share {
    #[arg(long)]
    company: String,
    #[arg(long)]
    maker: String,
    /// The maker's home unit as they share it.
    #[arg(long)]
    unit: String,
    /// The version the maker's PC placed the app's build under.
    #[arg(long)]
    version: String,
    /// Whom it is shared with, as a JSON array of targets.
    #[arg(long)]
    targets: String,
    /// The source bundle's file, `{"files": {<path>: <text>}}`.
    #[arg(long)]
    bundle: PathBuf,
    /// Whether a head must approve the version before anybody installs it.
    #[arg(long)]
    review_required: bool,
    /// The maker's language, which a plain text the item names no language for is read in.
    #[arg(long)]
    language: Option<String>,
    /// The repository's name, which names a plugin that names none itself.
    #[arg(long)]
    name: Option<String>,
    /// A file of what the publisher sets of the listing (docs/catalogue.md, 「The listing」).
    #[arg(long)]
    listing: Option<PathBuf>,
  },
  /// What the publisher sets of a plugin's listing, with no new version.
  Listing {
    #[arg(long)]
    company: String,
    id: String,
    /// A file of what it sets (docs/catalogue.md, 「The listing」).
    #[arg(long)]
    listing: PathBuf,
  },
  /// One picture of an app's listing, `{type, data}`.
  Picture {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    sha256: String,
  },
  /// A bundle read as an item and nothing kept: what a share of it would say it is.
  Preview {
    /// The source bundle's file, `{"files": {<path>: <text>}}`.
    #[arg(long)]
    bundle: PathBuf,
    /// The repository's name, which names a plugin that names none itself.
    #[arg(long)]
    name: Option<String>,
  },
  /// One locale's text of an item set, or cleared.
  Text {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    locale: String,
    #[arg(long, required_unless_present = "clear", requires = "description")]
    title: Option<String>,
    #[arg(long, required_unless_present = "clear", requires = "title")]
    description: Option<String>,
    /// The long description.
    #[arg(long, requires = "title", conflicts_with = "clear")]
    details: Option<String>,
    /// Whether a translation wrote it.
    #[arg(long, conflicts_with = "clear")]
    machine: bool,
    #[arg(long, conflicts_with_all = ["title", "description"])]
    clear: bool,
  },
  /// Every app's record, and with `--reader` the moment that reader last looked.
  List {
    #[arg(long)]
    company: String,
    #[arg(long)]
    reader: Option<String>,
  },
  /// One app's record.
  Show {
    #[arg(long)]
    company: String,
    id: String,
  },
  /// A version's source bundle, checked against the hash recorded as it was shared; the newest by default.
  Source {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    version: Option<String>,
  },
  /// The app withdrawn: no new install from now.
  Withdraw {
    #[arg(long)]
    company: String,
    id: String,
  },
  /// A version's review written.
  Review {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    version: String,
    /// `written` or `failed`.
    #[arg(long)]
    state: String,
    /// The file holding the report, or why none was written.
    #[arg(long)]
    report: PathBuf,
  },
  /// A version approved by a head.
  Approve {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    version: String,
    #[arg(long)]
    by: String,
  },
  /// A receiver's copy kept.
  Install {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    account: String,
    #[arg(long)]
    version: String,
    /// `self` or `unit`.
    #[arg(long)]
    how: String,
  },
  /// A receiver's copy let go.
  Uninstall {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    account: String,
  },
  /// Every app the leaver owns passed to another account.
  Pass {
    #[arg(long)]
    company: String,
    #[arg(long)]
    from: String,
    #[arg(long)]
    to: String,
  },
  /// The request to make an app a platform app.
  Promote {
    #[arg(long)]
    company: String,
    id: String,
    #[arg(long)]
    by: String,
    #[arg(long, default_value = "")]
    note: String,
  },
  /// Every company's requests to make an app a platform app.
  Promotions,
  /// The reader's looking at what was shared with them kept as now.
  Seen {
    #[arg(long)]
    company: String,
    #[arg(long)]
    account: String,
  },
}

fn listing_of(file: &Path) -> Result<mcp_host::catalogue::ListingEdit, String> {
  std::fs::read_to_string(file)
    .map_err(|why| format!("{}: {why}", file.display()))
    .and_then(|text| mcp_host::catalogue::ListingEdit::read(&text))
}

// One catalogue verb: what it keeps printed as JSON, or why it refused.
pub(super) fn catalogue_verb(data_root: &Path, verb: CatalogueVerb) -> ExitCode {
  use mcp_host::catalogue::{self as kept, Bundle, Catalogue, LocaleText, Share};

  let of = |company: &str| Catalogue::of(data_root, company);
  let record = |done: Result<kept::Record, String>| {
    done.and_then(|record| serde_json::to_value(record).map_err(|why| why.to_string()))
  };
  let mut said = Vec::new();
  let done: Result<serde_json::Value, String> = match verb {
    CatalogueVerb::Index {
      config,
      state,
      out,
      repository,
      api,
      git,
    } => build_index(&config, &state, &out, &repository, &api, &git, &mut said)
      .map(|()| serde_json::json!({ "index": out.join("index.json") })),
    CatalogueVerb::Share {
      company,
      maker,
      unit,
      version,
      targets,
      bundle,
      review_required,
      language,
      name,
      listing,
    } => (|| {
      let catalogue = of(&company)?;
      let targets: serde_json::Value =
        serde_json::from_str(&targets).map_err(|why| format!("the targets do not read: {why}"))?;
      let bundle: Bundle = std::fs::read_to_string(&bundle)
        .map_err(|why| why.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|why| why.to_string()))
        .map_err(|why| format!("the bundle {} does not read: {why}", bundle.display()))?;
      let chain = mcp_host::chain::Chain::of(data_root);
      let asked = Share {
        maker: &maker,
        unit: &unit,
        version: &version,
        targets,
        bundle,
        review_required,
        language: language.as_deref(),
        repository_name: name.as_deref(),
        listing: listing.as_deref().map(listing_of).transpose()?,
      };

      record(kept::share(&catalogue, &chain, &asked, &mut said))
    })(),
    CatalogueVerb::Text {
      company,
      id,
      locale,
      title,
      description,
      details,
      machine,
      clear,
    } => of(&company).and_then(|catalogue| {
      let text = match (clear, title.as_deref(), description.as_deref()) {
        (false, Some(title), Some(description)) => Some(LocaleText {
          title,
          description,
          details: details.as_deref(),
        }),
        _ => None,
      };

      record(kept::set_text(&catalogue, &id, &locale, text, machine))
    }),
    CatalogueVerb::Listing {
      company,
      id,
      listing,
    } => of(&company)
      .and_then(|catalogue| record(kept::set_listing(&catalogue, &id, &listing_of(&listing)?, &mut said))),
    CatalogueVerb::Picture {
      company,
      id,
      sha256,
    } => of(&company).and_then(|catalogue| catalogue.picture(&id, &sha256)),
    CatalogueVerb::List { company, reader } => of(&company).map(|catalogue| {
      let apps = catalogue.list();
      let seen = reader.as_deref().and_then(|reader| catalogue.seen_at(reader));

      serde_json::json!({ "apps": apps, "seenAt": seen })
    }),
    CatalogueVerb::Show { company, id } => of(&company).and_then(|catalogue| {
      record(
        catalogue
          .get(&id)
          .ok_or_else(|| format!("the catalogue of {company} holds no app {id}")),
      )
    }),
    CatalogueVerb::Source {
      company,
      id,
      version,
    } => of(&company).and_then(|catalogue| catalogue.source(&id, version.as_deref())),
    CatalogueVerb::Withdraw { company, id } => {
      of(&company).and_then(|catalogue| record(kept::withdraw(&catalogue, &id)))
    }
    CatalogueVerb::Review {
      company,
      id,
      version,
      state,
      report,
    } => of(&company).and_then(|catalogue| {
      let text = std::fs::read_to_string(&report).map_err(|why| format!("{}: {why}", report.display()))?;

      record(kept::review(&catalogue, &id, &version, &state, &text))
    }),
    CatalogueVerb::Approve {
      company,
      id,
      version,
      by,
    } => of(&company).and_then(|catalogue| record(kept::approve(&catalogue, &id, &version, &by))),
    CatalogueVerb::Install {
      company,
      id,
      account,
      version,
      how,
    } => {
      of(&company).and_then(|catalogue| record(kept::install(&catalogue, &id, &account, &version, &how)))
    }
    CatalogueVerb::Uninstall {
      company,
      id,
      account,
    } => of(&company).and_then(|catalogue| record(kept::uninstall(&catalogue, &id, &account))),
    CatalogueVerb::Pass { company, from, to } => of(&company)
      .and_then(|catalogue| kept::pass(&catalogue, &from, &to))
      .map(|passed| serde_json::json!(passed)),
    CatalogueVerb::Promote {
      company,
      id,
      by,
      note,
    } => of(&company).and_then(|catalogue| record(kept::promote(&catalogue, &id, &by, &note))),
    CatalogueVerb::Promotions => Ok(serde_json::Value::Array(kept::promotions(data_root))),
    CatalogueVerb::Preview { bundle, name } => std::fs::read_to_string(&bundle)
      .map_err(|why| format!("the bundle could not be read: {why}"))
      .and_then(|text| {
        serde_json::from_str::<Bundle>(&text)
          .map_err(|why| format!("the bundle {} does not read: {why}", bundle.display()))
      })
      .and_then(|bundle| kept::preview(data_root, &bundle, name.as_deref())),
    CatalogueVerb::Seen { company, account } => of(&company)
      .and_then(|catalogue| catalogue.seen(&account))
      .map(|at| serde_json::json!({ "at": at })),
  };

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
