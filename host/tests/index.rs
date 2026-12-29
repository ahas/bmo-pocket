//! The repositories of a topic found on a stand-in for GitHub's API: a search past what one query hands out split, a
//! search not answered whole failing, and a repository the search left out dropped only where it is gone, private,
//! blocked or no longer carries the topic.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chrono::DateTime;
use mcp_host::catalogue::index::Github;
use serde_json::{Value, json};

struct Stand {
  created: Vec<i64>,
  incomplete: bool,
  asked: AtomicUsize,
}

fn repository(name: &str, private: bool, topic: &str) -> Value {
  json!({ "full_name": name, "private": private, "stargazers_count": 3, "pushed_at": null, "topics": [topic] })
}

// The first request is limited, so every test passes through a wait that names no time.
async fn search(State(stand): State<Arc<Stand>>, Query(words): Query<HashMap<String, String>>) -> Response {
  if stand.asked.fetch_add(1, Ordering::Relaxed) == 0 {
    return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "0")]).into_response();
  }

  let span = words["q"].split_once("created:").map(|(_, span)| {
    let (from, to) = span.split_once("..").unwrap();
    let at = |one: &str| DateTime::parse_from_rfc3339(one).unwrap().timestamp();

    (at(from), at(to))
  });
  let matching: Vec<usize> = (0..stand.created.len())
    .filter(|one| span.is_none_or(|(from, to)| (from..=to).contains(&stand.created[*one])))
    .collect();
  let page: usize = words["page"].parse().unwrap();
  let items: Vec<Value> = matching
    .iter()
    .take(1000)
    .skip((page - 1) * 100)
    .take(100)
    .map(|one| repository(&format!("maker/plugin-{one}"), false, "plug"))
    .collect();

  axum::Json(
    json!({ "total_count": matching.len(), "incomplete_results": stand.incomplete, "items": items }),
  )
  .into_response()
}

async fn one(Path((_, name)): Path<(String, String)>, headers: HeaderMap) -> Response {
  assert_eq!(headers["authorization"], "Bearer key");

  match name.as_str() {
    "kept" => axum::Json(repository("Maker/Kept", false, "plug")).into_response(),
    "hidden" => axum::Json(repository("maker/hidden", true, "plug")).into_response(),
    "untagged" => axum::Json(repository("maker/untagged", false, "other")).into_response(),
    "blocked" => (StatusCode::FORBIDDEN, "Repository access blocked").into_response(),
    "taken-down" => StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS.into_response(),
    "broken" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    _ => StatusCode::NOT_FOUND.into_response(),
  }
}

async fn github(created: Vec<i64>, incomplete: bool) -> Github {
  let stand = Arc::new(Stand {
    created,
    incomplete,
    asked: AtomicUsize::new(0),
  });
  let app = Router::new()
    .route("/search/repositories", get(search))
    .route("/repos/{owner}/{name}", get(one))
    .with_state(stand);
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let address = format!("http://{}", listener.local_addr().unwrap());

  tokio::spawn(async move { axum::serve(listener, app).await });

  Github::new(&address, Some("key".to_owned())).unwrap()
}

#[tokio::test]
async fn a_search_past_what_one_query_hands_out_is_split_until_all_are_found() {
  // 2,500 repositories created a day apart from 2010.
  let created = (0..2500).map(|one| 1_262_304_000 + one * 86_400).collect();
  let found = github(created, false).await.discover("plug", &[]).await.unwrap();

  assert_eq!(found.len(), 2500);
}

#[tokio::test]
async fn an_incomplete_search_fails_and_lists_nothing() {
  let github = github(vec![1_262_304_000], true).await;
  let why = github.discover("plug", &["maker/gone".to_owned()]).await.unwrap_err();

  assert!(why.contains("incomplete"), "{why}");
}

#[tokio::test]
async fn a_repository_the_search_left_out_is_dropped_only_where_it_no_longer_stands() {
  let github = github(vec![1_262_304_000], false).await;
  let known: Vec<String> = ["plugin-0", "kept", "gone", "hidden", "untagged", "blocked", "taken-down"]
    .iter()
    .map(|name| format!("maker/{name}"))
    .collect();
  let found = github.discover("plug", &known).await.unwrap();
  let names: Vec<&str> = found.iter().map(|one| one.repository.as_str()).collect();

  assert_eq!(names, ["Maker/Kept", "maker/plugin-0"]);

  let why = github.discover("plug", &["maker/broken".to_owned()]).await.unwrap_err();

  assert!(why.contains("500"), "{why}");
}
