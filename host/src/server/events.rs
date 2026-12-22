//! The stream of events on the control socket (docs/api.md, 「The control socket」).

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bmo_pocket_client::{Event, EventPage, EventQuery};

use super::{Caller, Control, malformed};
use crate::error::HostError;
use crate::events::Events;
use crate::handler::Host;

/// How often a stream with nothing to say says it is open.
const PING: Duration = Duration::from_secs(15);

// One event as its frame of the stream: its number, its kind as the event's name, and the event as JSON.
fn frame(event: &Event) -> Bytes {
  let data = serde_json::to_string(event).unwrap_or_default();

  Bytes::from(format!("id: {}\nevent: {}\ndata: {data}\n\n", event.id, event.kind.as_str()))
}

// Where a stream stands: the last number it went past, what it holds to write, and which kinds it writes.
struct Reading {
  host: Arc<Host>,
  cursor: i64,
  pending: VecDeque<Event>,
  kinds: Option<BTreeSet<String>>,
  latest: tokio::sync::watch::Receiver<i64>,
  stopping: tokio::sync::watch::Receiver<bool>,
}

fn wanted(kinds: Option<&BTreeSet<String>>, event: &Event) -> bool {
  kinds.is_none_or(|kinds| kinds.contains(event.kind.as_str()))
}

impl Reading {
  // The next frame: an event held past the cursor, a ping after a quiet while, or none once the host stops or the
  // reader fell behind the window, which its next connection is told.
  async fn next(mut self) -> Option<(Result<Bytes, std::convert::Infallible>, Self)> {
    loop {
      if let Some(event) = self.pending.pop_front() {
        self.cursor = event.id;

        if wanted(self.kinds.as_ref(), &event) {
          return Some((Ok(frame(&event)), self));
        }

        continue;
      }

      if *self.stopping.borrow() {
        return None;
      }

      self.latest.borrow_and_update();

      match self.host.placed.events.after(Some(self.cursor)) {
        Ok(found) if !found.is_empty() => {
          self.pending = found.into();
          continue;
        }
        Ok(_) => {}
        Err(_) => return None,
      }

      tokio::select! {
        changed = self.latest.changed() => {
          if changed.is_err() {
            return None;
          }
        }
        _ = self.stopping.changed() => {}
        () = tokio::time::sleep(PING) => return Some((Ok(Bytes::from_static(b": ping\n\n")), self)),
      }
    }
  }
}

// The cursor a reader resumes after: `after`, else `Last-Event-ID`.
fn cursor(asked: &EventQuery, headers: &HeaderMap) -> Result<Option<i64>, HostError> {
  if asked.after.is_some() {
    return Ok(asked.after);
  }

  headers
    .get("last-event-id")
    .map(|value| {
      value
        .to_str()
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
        .ok_or_else(|| HostError::MalformedRequest("`Last-Event-ID` is not an event's number".to_owned()))
    })
    .transpose()
}

// The events held after the cursor, or why the cursor is gone.
fn held_after(events: &Events, after: Option<i64>) -> Result<Vec<Event>, HostError> {
  events.after(after).map_err(|gone| HostError::Gone {
    after: after.unwrap_or(gone.floor),
    floor: gone.floor,
  })
}

// The event stream, to the issuer and no session: server-sent events after the cursor and on as each is
// published, or with `Accept: application/json` a page of the events held.
pub(super) async fn events(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  headers: HeaderMap,
  asked: Result<Query<EventQuery>, QueryRejection>,
) -> Result<Response, HostError> {
  caller.issuer()?;

  let Query(asked) = asked.map_err(malformed)?;

  if asked.limit == Some(0) {
    return Err(HostError::MalformedRequest("`limit` is a positive integer".to_owned()));
  }

  let after = cursor(&asked, &headers)?;
  let kinds: Option<BTreeSet<String>> = asked.kinds.as_deref().map(|kinds| {
    kinds
      .split(',')
      .map(str::trim)
      .filter(|kind| !kind.is_empty())
      .map(str::to_owned)
      .collect()
  });
  let events = &control.host.placed.events;
  let paged = headers
    .get(header::ACCEPT)
    .and_then(|value| value.to_str().ok())
    .is_some_and(|accept| accept.contains("application/json"));

  if paged {
    let mut items: Vec<Event> = held_after(events, after)?
      .into_iter()
      .filter(|event| wanted(kinds.as_ref(), event))
      .collect();
    let more = asked.limit.is_some_and(|limit| items.len() > limit as usize);

    items.truncate(asked.limit.map_or(usize::MAX, |limit| limit as usize));
    return Ok(Json(EventPage { items, more }).into_response());
  }

  let (cursor, pending) = match after {
    Some(after) => (after, held_after(events, Some(after))?.into()),
    None => (events.last(), VecDeque::new()),
  };
  let reading = Reading {
    host: control.host.clone(),
    cursor,
    pending,
    kinds,
    latest: events.watch(),
    stopping: events.stopping(),
  };
  let body = Body::from_stream(futures_util::stream::unfold(reading, Reading::next));
  let mut response = (StatusCode::OK, body).into_response();
  let said = response.headers_mut();

  said.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
  said.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
  Ok(response)
}
