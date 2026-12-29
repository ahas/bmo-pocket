//! The repositories a public index lists, found on GitHub by their topic. A search that cannot be read whole is an
//! error and no shorter list, so a run that fails lists nothing and drops nothing.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::header::{ACCEPT, HeaderMap, RETRY_AFTER};
use reqwest::{Response, StatusCode};
use serde::Deserialize;

const PAGE: usize = 100;
// The most results GitHub answers of one query.
const SEARCH_MOST: usize = 1000;
const INCOMPLETE_TRIES: usize = 3;
const LIMITED_TRIES: usize = 5;
const LIMITED_WAIT: Duration = Duration::from_secs(60);
const REQUEST_WAIT: Duration = Duration::from_secs(30);
// Before the first repository of GitHub.
const FIRST_CREATED: i64 = 1_167_609_600;

/// One repository found.
#[derive(Clone, Debug)]
pub struct Found {
  /// `<owner>/<name>`.
  pub repository: String,
  pub stars: u64,
  pub pushed_at: Option<String>,
  pub topics: Vec<String>,
}

#[derive(Deserialize)]
struct Repository {
  full_name: String,
  private: bool,
  stargazers_count: u64,
  pushed_at: Option<String>,
  #[serde(default)]
  topics: Vec<String>,
}

#[derive(Deserialize)]
struct Page {
  total_count: usize,
  incomplete_results: bool,
  items: Vec<Repository>,
}

impl Repository {
  fn listed(&self, topic: &str) -> bool {
    !self.private && self.topics.iter().any(|one| one.eq_ignore_ascii_case(topic))
  }

  fn found(self) -> (String, Found) {
    let key = self.full_name.to_ascii_lowercase();
    let found = Found {
      repository: self.full_name,
      stars: self.stargazers_count,
      pushed_at: self.pushed_at,
      topics: self.topics,
    };

    (key, found)
  }
}

/// GitHub's API at one address, asked with a token where one is given.
pub struct Github {
  api: String,
  token: Option<String>,
  client: reqwest::Client,
}

impl Github {
  pub fn new(api: &str, token: Option<String>) -> Result<Self, String> {
    let client = reqwest::Client::builder()
      .user_agent("bmo-pocket")
      .timeout(REQUEST_WAIT)
      .build()
      .map_err(|why| format!("GitHub cannot be asked: {why}"))?;

    Ok(Self {
      api: api.trim_end_matches('/').to_owned(),
      token,
      client,
    })
  }

  /// Every public repository carrying `topic`, forks among them, and each of `known` that the search left out and
  /// that is still there, public and carrying it. Ordered by name, case aside.
  pub async fn discover(&self, topic: &str, known: &[String]) -> Result<Vec<Found>, String> {
    let mut found = self.search(topic).await?;

    for repository in known {
      if !found.contains_key(&repository.to_ascii_lowercase())
        && let Some(still) = self.repository(repository).await?
        && still.listed(topic)
      {
        let (key, one) = still.found();

        found.insert(key, one);
      }
    }

    Ok(found.into_values().collect())
  }

  // A query answering more than GitHub hands out is split by when the repositories were created, in halves, until
  // each half is within it.
  async fn search(&self, topic: &str) -> Result<BTreeMap<String, Found>, String> {
    let query = format!("topic:{topic} fork:true");
    let mut found = BTreeMap::new();
    let mut spans = vec![None];

    while let Some(span) = spans.pop() {
      let asked = match span {
        None => query.clone(),
        Some((from, to)) => format!("{query} created:{}..{}", instant(from), instant(to)),
      };
      let first = self.page(&asked, 1).await?;

      if first.total_count > SEARCH_MOST {
        let (from, to) = span.unwrap_or((FIRST_CREATED, Utc::now().timestamp()));

        if from >= to {
          return Err(format!(
            "more than {SEARCH_MOST} repositories answer {asked:?}, which cannot be split"
          ));
        }

        let middle = from + (to - from) / 2;

        spans.extend([Some((from, middle)), Some((middle + 1, to))]);
        continue;
      }

      let pages = first.total_count.div_ceil(PAGE);
      let mut items = first.items;

      for page in 2..=pages {
        items.extend(self.page(&asked, page).await?.items);
      }

      found.extend(items.into_iter().filter(|one| !one.private).map(Repository::found));
    }

    Ok(found)
  }

  async fn page(&self, query: &str, page: usize) -> Result<Page, String> {
    let words = [("q", query.to_owned()), ("per_page", PAGE.to_string()), ("page", page.to_string())];

    for _ in 0..INCOMPLETE_TRIES {
      let answer = self.get("/search/repositories", &words).await?;

      if !answer.status().is_success() {
        return Err(format!("GitHub's search answered {}", answer.status()));
      }

      let read: Page =
        answer.json().await.map_err(|why| format!("GitHub's search does not read: {why}"))?;

      if !read.incomplete_results {
        return Ok(read);
      }
    }

    Err(format!("GitHub's search of {query:?} stayed incomplete"))
  }

  // The repository as it stands, none where it is gone or blocked. A renamed one answers under its new name.
  async fn repository(&self, repository: &str) -> Result<Option<Repository>, String> {
    let answer = self.get(&format!("/repos/{repository}"), &[]).await?;
    let status = answer.status();

    if status == StatusCode::NOT_FOUND || status == StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS {
      return Ok(None);
    }

    if status.is_success() {
      return answer
        .json()
        .await
        .map(Some)
        .map_err(|why| format!("{repository} does not read: {why}"));
    }

    let said = answer.text().await.unwrap_or_default();

    if status == StatusCode::FORBIDDEN && said.contains("Repository access blocked") {
      return Ok(None);
    }

    Err(format!("GitHub answered {status} about {repository}"))
  }

  // One GET, asked again after the wait a rate limit names.
  async fn get(&self, path: &str, words: &[(&str, String)]) -> Result<Response, String> {
    for _ in 0..LIMITED_TRIES {
      let mut request = self
        .client
        .get(format!("{}{path}", self.api))
        .header(ACCEPT, "application/vnd.github+json")
        .query(words);

      if let Some(token) = &self.token {
        request = request.bearer_auth(token);
      }

      let answer = request.send().await.map_err(|why| format!("GitHub did not answer {path}: {why}"))?;

      match limited(answer.status(), answer.headers()) {
        Some(wait) => tokio::time::sleep(wait).await,
        None => return Ok(answer),
      }
    }

    Err(format!("GitHub kept limiting {path}"))
  }
}

fn instant(seconds: i64) -> String {
  DateTime::from_timestamp(seconds, 0)
    .unwrap_or_default()
    .to_rfc3339_opts(SecondsFormat::Secs, true)
}

// How long to wait before asking again, where the answer is a rate limit's.
fn limited(status: StatusCode, headers: &HeaderMap) -> Option<Duration> {
  if status != StatusCode::FORBIDDEN && status != StatusCode::TOO_MANY_REQUESTS {
    return None;
  }

  let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();

  if let Some(seconds) = number(RETRY_AFTER.as_str()) {
    return Some(Duration::from_secs(seconds));
  }

  if number("x-ratelimit-remaining") == Some(0)
    && let Some(reset) = number("x-ratelimit-reset")
  {
    let now = u64::try_from(Utc::now().timestamp()).unwrap_or_default();

    return Some(Duration::from_secs(if reset > now { reset - now + 1 } else { 0 }));
  }

  (status == StatusCode::TOO_MANY_REQUESTS).then_some(LIMITED_WAIT)
}
