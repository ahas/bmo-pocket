//! Where the catalogue reads what stands outside the host: each the public address unless the environment names
//! another, a mirror or a test's stand-in.

use std::env;

const GITHUB: &str = "https://github.com";
const CLAWHUB: &str = "https://clawhub.ai";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstreams {
  /// Where `<owner>/<name>.git` of GitHub is cloned from.
  pub github: String,
  /// Where the public lists' files are read, each under the host and path of its own address, where named.
  pub lists: Option<String>,
  /// Where the listed icons are read, the icons' own host a folder under it, where named.
  pub icons: Option<String>,
  pub clawhub: String,
}

impl Default for Upstreams {
  fn default() -> Self {
    Self {
      github: GITHUB.to_owned(),
      lists: None,
      icons: None,
      clawhub: CLAWHUB.to_owned(),
    }
  }
}

impl Upstreams {
  pub fn from_env() -> Self {
    let named = |name: &str| env::var(name).ok().filter(|value| !value.trim().is_empty());
    let public = Self::default();

    Self {
      github: named("BMO_CATALOGUE_GITHUB_BASE").unwrap_or(public.github),
      lists: named("BMO_CATALOGUE_INDEX_BASE"),
      icons: named("BMO_CATALOGUE_PICTURE_BASE"),
      clawhub: named("BMO_CATALOGUE_CLAWHUB_BASE").unwrap_or(public.clawhub),
    }
  }
}
