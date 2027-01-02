//! The host's faces: the namespaces sessions call on the loopback port, each behind a tool session's bearer token;
//! the control socket, where every route takes the issuer token, a tool session's or a unit's key; and the
//! console face, where the console token or a unit's key reaches the screen's bundle and the control
//! socket's reads (docs/mcp-host.md, 「Tokens」; docs/api.md, 「The control socket」 and 「The console face」).
//! "The issuer" below is the holder of the issuer token or a unit calling under a key that holds the
//! relation the route asks.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use bmo_chain::KEY_TAKEN;
use bmo_pocket_client::{
  CallInHand, CancelRequest, Claim, ClaimRequest, Health, Line, NameQuery, Namespace, NamespacePage,
  Schedule, SchedulePage, ScreenCallRequest, ScreenPage, Server, ServerPage, SessionPage, SessionQuery,
  SlotCallRequest, StandingSession, TimeQuery, Tool, ToolCall, ToolCallRequest, ToolPage, ToolResult,
  ToolSession, UseQuery,
};
use bmo_tool::manifest::PERSONAL_NAMESPACE;
use bmo_tool::{Session, SessionRequest};
use serde_json::Value;

use crate::account::{Admission, HOST, SLOT_RECORDS, TOOLBOOK as TOOLBOOK_SHARED, subject_of};
use crate::async_calls::{self, AsyncCalls};
use crate::drain::InHand;
use crate::error::{HostError, KeyRefused};
use crate::handler::{Claimant, Entry, Host, Refusal};
use crate::records::{Reach, Records};
use crate::schedule::Schedules;
use crate::screens::{self, ScreenFiles, read_screen};

mod catalogue;
mod console;
mod events;
mod tools_face;

pub use console::{Screen, console};
use events::events;
pub use tools_face::{Tools, tools};

// The token a request carries, as `Authorization: Bearer <token>`.
fn bearer(request: &Request) -> Option<&str> {
  let value = request.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
  let (scheme, token) = value.split_once(' ')?;

  scheme
    .eq_ignore_ascii_case("bearer")
    .then(|| token.trim())
    .filter(|token| !token.is_empty())
}

// Every namespace stands behind this: the token names a record, and the record goes on with the
// request for the handler to serve by, with what its servers are marked reached by.
async fn authorise(
  State(gate): State<(Arc<Records>, Arc<Host>)>,
  request: Request,
  next: Next,
) -> Response {
  if !request.headers().contains_key(header::AUTHORIZATION) {
    return HostError::NoToken.into_response();
  }

  authorise_where_named(State(gate), request, next).await
}

// The toolbook stands behind this: a request carrying no `Authorization` header at all goes on with no session,
// read from the whole catalogue (docs/toolbook.md, 「Read with no session」), where the host's own lines open that
// read to everyone; one carrying any is authorised as a namespace's is, so a header of another scheme, a blank token
// or one that does not read is refused.
async fn authorise_where_named(
  State((records, host)): State<(Arc<Records>, Arc<Host>)>,
  mut request: Request,
  next: Next,
) -> Response {
  if !request.headers().contains_key(header::AUTHORIZATION) {
    if !host.account.opens_to_anyone("viewer", TOOLBOOK_SHARED) {
      return HostError::NoToken.into_response();
    }

    return next.run(request).await;
  }

  let Some(token) = bearer(&request) else {
    return HostError::NoToken.into_response();
  };
  let Some((id, session)) = records.get(token) else {
    return HostError::UnknownToken.into_response();
  };

  // What the person the session acts for holds is asked afresh as each request comes.
  host.account.renew(&session).await;
  request.extensions_mut().insert::<Arc<Session>>(session);
  request.extensions_mut().insert(Reach {
    records: records.clone(),
    id,
  });
  next.run(request).await
}

// What the control socket's routes and the console face's reads stand on: the records, the host it asks for the
// catalogue, and the schedules.
#[derive(Clone)]
struct Control {
  records: Arc<Records>,
  host: Arc<Host>,
  schedules: Arc<Schedules>,
  calls: Arc<AsyncCalls>,
}

// Every asynchronous call the host keeps, for the issuer and no session: across every session, oldest
// first, each as one call is answered, narrowed to a state and to the agent a call's wake is for where the
// query names them.
async fn use_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  asked: Result<Query<UseQuery>, QueryRejection>,
) -> Result<Json<Value>, HostError> {
  caller.issuer()?;

  let Query(asked) = asked.map_err(malformed)?;
  let named = |call: &Value, field: &str, wanted: &Option<String>| {
    wanted.as_deref().is_none_or(|wanted| call[field].as_str() == Some(wanted))
  };
  let calls: Vec<Value> = control
    .calls
    .list()
    .into_iter()
    .filter(|call| named(call, "state", &asked.state) && named(call, "agent", &asked.agent))
    .collect();

  Ok(Json(async_calls::page(calls)))
}

// One call still running cancelled by the issuer (docs/api.md, 「Asynchronous calls」): ended where it stands and kept
// `cancelled`, its wake owed as any end's is; a call that already ended answered as it stands.
async fn cancel_use(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(id): Path<String>,
  body: Bytes,
) -> Result<Json<Value>, HostError> {
  caller.issuer()?;

  let asked = cancel_asked(&body)?;
  let reason = asked.reason.as_deref();
  let call = control
    .calls
    .cancel(&control.host, &control.records, &id, reason)
    .await
    .map_err(HostError::HostUnreached)?;

  call.map(Json).ok_or(HostError::UnknownCall(id))
}

// What a cancel is asked, its body left out where no reason is given.
fn cancel_asked(body: &[u8]) -> Result<CancelRequest, HostError> {
  if body.is_empty() {
    return Ok(CancelRequest::default());
  }

  serde_json::from_slice(body).map_err(|why| HostError::MalformedRequest(why.to_string()))
}

// One call in hand cancelled by the issuer (docs/mcp-host.md, 「The host's stop」), this host's own or else that of
// the stopping host holding it, answered as it was named.
async fn cancel_call(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(id): Path<String>,
  body: Bytes,
) -> Result<Json<CallInHand>, HostError> {
  caller.issuer()?;

  let asked = cancel_asked(&body)?;
  let reason = asked.reason.as_deref();
  let call = match cancel_here(&control.host, &id, reason) {
    Some(call) => Some(call),
    None => control.host.earlier.cancel(&id, reason).await.map_err(HostError::HostUnreached)?,
  };

  call.map(Json).ok_or(HostError::UnknownCall(id))
}

fn named(call: InHand, stopping: bool) -> CallInHand {
  CallInHand {
    id: call.id,
    entry: call.entry,
    holder: call.holder,
    started_at: call.started_at,
    stopping,
  }
}

fn held_here(host: &Host) -> Vec<CallInHand> {
  let stopping = host.drain.is_stopping();

  host.drain.in_hand().into_iter().map(|call| named(call, stopping)).collect()
}

fn cancel_here(host: &Host, id: &str, reason: Option<&str>) -> Option<CallInHand> {
  host.drain.cancel(id, reason).map(|call| named(call, host.drain.is_stopping()))
}

// The calls this host alone holds, as another host of its folder reads them.
async fn own_calls(State(control): State<Control>) -> Json<Vec<CallInHand>> {
  Json(held_here(&control.host))
}

// One call this host holds cancelled, asked of its own socket: never handed on to another host.
async fn cancel_own(
  State(control): State<Control>,
  Path(id): Path<String>,
  body: Bytes,
) -> Result<Json<CallInHand>, HostError> {
  let asked = cancel_asked(&body)?;
  let call = cancel_here(&control.host, &id, asked.reason.as_deref());

  call.map(Json).ok_or(HostError::UnknownCall(id))
}

// A host's own socket takes the issuer token alone: what another host of its folder asks with.
async fn authorise_issuer(State(issuer): State<Arc<str>>, mut request: Request, next: Next) -> Response {
  match bearer(&request) {
    None => HostError::NoToken.into_response(),
    Some(token) if token != &*issuer => HostError::UnknownToken.into_response(),
    Some(_) => {
      request.extensions_mut().insert(Caller::Issuer);
      next.run(request).await
    }
  }
}

/// A host's own socket beside the control socket (docs/mcp-host.md, 「The host's stop」): the calls it holds listed,
/// and one of them or one asynchronous call cancelled.
pub fn own(
  records: Arc<Records>,
  host: Arc<Host>,
  schedules: Arc<Schedules>,
  calls: Arc<AsyncCalls>,
  issuer: String,
) -> Router {
  let state = Control {
    records,
    host,
    schedules,
    calls,
  };

  Router::new()
    .route("/calls", get(own_calls))
    .route("/calls/{id}/cancel", post(cancel_own))
    .route("/uses/{id}/cancel", post(cancel_use))
    .fallback(unknown_route)
    .method_not_allowed_fallback(method_not_allowed)
    .layer(middleware::from_fn_with_state(Arc::<str>::from(issuer), authorise_issuer))
    .with_state(state)
}

/// Who a control request was made by, as its token says: the issuer, a unit calling under its key, or a tool
/// session.
#[derive(Clone)]
pub enum Caller {
  Issuer,
  /// A unit calling under a key the account service says holds the relation the route asks of it on the host.
  Keyed(String),
  /// A unit whose key may only issue a tool session of slots.
  SlotIssuer,
  Session(Arc<Session>),
}

impl Caller {
  // Every entry the token sees: the issuer every entry, those for the system alone among them, and a session the
  // entries its record holds.
  fn entries(&self, host: &Host) -> Vec<Entry> {
    match self {
      Self::Issuer | Self::Keyed(_) => host.every(),
      Self::Session(session) => host.reached(session),
      Self::SlotIssuer => Vec::new(),
    }
  }

  fn session(&self) -> Result<&Arc<Session>, HostError> {
    match self {
      Self::Session(session) => Ok(session),
      Self::Issuer | Self::Keyed(_) | Self::SlotIssuer => Err(HostError::SessionOnly),
    }
  }

  fn issuer(&self) -> Result<(), HostError> {
    match self {
      Self::Issuer | Self::Keyed(_) => Ok(()),
      Self::Session(_) | Self::SlotIssuer => Err(HostError::IssuerOnly),
    }
  }
}

// What a request of this method asks of the unit that makes it, as a relation on the host: a read views it, any other
// writes it.
fn relation_for(method: &http::Method) -> &'static str {
  if method == http::Method::GET || method == http::Method::HEAD {
    "viewer"
  } else {
    "editor"
  }
}

// A key the account service was asked of, as the caller it makes or the refusal it earns: refused 403 where its unit
// does not hold the relation, and 401 where no unit has the key, as a token nothing knows is, or where the
// account service did not answer.
async fn keyed(host: &Host, key: &str, relation: &str, person: Option<&str>) -> Result<Caller, HostError> {
  match host.account.admit(key, relation, HOST, person).await {
    None | Some(Admission::Unknown) => Err(HostError::UnknownToken),
    Some(Admission::Held(_)) => Ok(Caller::Keyed(key.to_owned())),
    Some(Admission::Refused) => Err(HostError::KeyNotHeld(relation.to_owned())),
    Some(Admission::Unchecked(why)) => Err(HostError::KeyUnchecked(why)),
  }
}

// A key on the control socket: what it holds on the host, or, on the one route that issues a tool session, the
// right to issue a record of slots alone.
async fn control_key(host: &Host, key: &str, relation: &str, issuing: bool) -> Result<Caller, HostError> {
  let refused = match keyed(host, key, relation, None).await {
    Err(refused @ HostError::KeyNotHeld(_)) if issuing => refused,
    answered => return answered,
  };

  match host.account.admit(key, "editor", SLOT_RECORDS, None).await {
    Some(Admission::Held(_)) => Ok(Caller::SlotIssuer),
    Some(Admission::Unchecked(why)) => Err(HostError::KeyUnchecked(why)),
    _ => Err(refused),
  }
}

// Every control route stands behind this: the token is the issuer's, names a tool session, or is the key of a unit
// the account service says may make the call, and who made the request goes on with it. The answer to a key let in
// says it was taken, unless it refuses the key for what it holds.
async fn authorise_control(
  State((records, issuer, host)): State<(Arc<Records>, Arc<str>, Arc<Host>)>,
  mut request: Request,
  next: Next,
) -> Response {
  let Some(token) = bearer(&request) else {
    return HostError::NoToken.into_response();
  };
  let caller = if token == &*issuer {
    Caller::Issuer
  } else {
    match records.get(token) {
      Some((_, session)) => {
        host.account.renew(&session).await;
        Caller::Session(session)
      }
      None => {
        let relation = relation_for(request.method());
        let issuing = request.method() == http::Method::POST && request.uri().path() == "/tool-sessions";

        match control_key(&host, token, relation, issuing).await {
          Ok(caller) => caller,
          Err(refusal) => return refusal.into_response(),
        }
      }
    }
  };

  let keyed = matches!(caller, Caller::Keyed(_) | Caller::SlotIssuer);
  request.extensions_mut().insert(caller);
  let answer = next.run(request).await;

  if keyed { mark_taken(answer) } else { answer }
}

// Says on the answer to a key that it was taken, unless the answer refuses the key for what it holds.
fn mark_taken(mut answer: Response) -> Response {
  if answer.extensions().get::<KeyRefused>().is_none() {
    answer.headers_mut().insert(KEY_TAKEN, HeaderValue::from_static("1"));
  }

  answer
}

// Why a key's call for a person was refused: the person's where the unit does act for them, else the key's.
async fn refused_for(host: &Host, key: &str, person: &str) -> HostError {
  let object = format!("pocket/user:{}", person.trim_start_matches("user:"));

  match host.account.admit(key, "act_for", &object, None).await {
    Some(Admission::Held(_)) => HostError::PersonNotHeld(person.to_owned()),
    _ => HostError::KeyNotHeld(format!("act for {person}")),
  }
}

fn malformed(why: QueryRejection) -> HostError {
  HostError::MalformedRequest(why.body_text())
}

/// A page of members keyed by name: those whose names sort after the cursor, in order of name, at most `limit` of
/// them, and whether more stand past the last; refused for a limit of none.
pub fn page_by_name<T>(
  mut every: Vec<T>,
  name: impl Fn(&T) -> String,
  after: Option<&str>,
  limit: Option<u32>,
) -> Result<(Vec<T>, bool), String> {
  if limit == Some(0) {
    return Err("`limit` is a positive integer".to_owned());
  }

  every.sort_by_key(&name);

  if let Some(after) = after {
    every.retain(|one| name(one).as_str() > after);
  }

  let more = limit.is_some_and(|limit| every.len() > limit as usize);

  every.truncate(limit.map_or(usize::MAX, |limit| limit as usize));
  Ok((every, more))
}

/// A page of members keyed by time, already in the order they are answered in: those due after the cursor, at
/// most `limit` of them and every one due at the last one's time beside it, so no run of equal times is split, and
/// whether more stand past the last; refused for a limit of none.
pub fn page_by_time<T>(
  mut every: Vec<T>,
  at: impl Fn(&T) -> i64,
  after: Option<i64>,
  limit: Option<u32>,
) -> Result<(Vec<T>, bool), String> {
  if limit == Some(0) {
    return Err("`limit` is a positive integer".to_owned());
  }

  if let Some(after) = after {
    every.retain(|one| at(one) > after);
  }

  let Some(limit) = limit.map(|limit| limit as usize).filter(|limit| *limit < every.len()) else {
    return Ok((every, false));
  };
  let last = at(&every[limit - 1]);
  let end = every[limit..]
    .iter()
    .position(|one| at(one) != last)
    .map_or(every.len(), |run| limit + run);
  let more = end < every.len();

  every.truncate(end);
  Ok((every, more))
}

// The entries of every namespace the token sees, by namespace.
fn by_namespace(entries: Vec<Entry>) -> BTreeMap<String, Vec<Entry>> {
  let mut grouped: BTreeMap<String, Vec<Entry>> = BTreeMap::new();

  for entry in entries {
    grouped.entry(entry.namespace().to_owned()).or_default().push(entry);
  }

  grouped
}

impl Control {
  // A namespace the token sees, of its entries.
  fn namespace(&self, name: String, held: &[Entry]) -> Namespace {
    Namespace {
      facts: self.host.facts(held),
      tool_count: u32::try_from(held.len()).unwrap_or(u32::MAX),
      name,
    }
  }

  // The entries of one namespace the token sees; refused where it sees none.
  fn held_in(&self, caller: &Caller, namespace: &str) -> Result<Vec<Entry>, HostError> {
    let held: Vec<Entry> = caller
      .entries(&self.host)
      .into_iter()
      .filter(|entry| entry.namespace() == namespace)
      .collect();

    if held.is_empty() {
      return Err(HostError::UnknownNamespace(namespace.to_owned()));
    }

    Ok(held)
  }
}

async fn health(State(state): State<Control>) -> Json<Health> {
  let mut in_hand = held_here(&state.host);

  in_hand.extend(state.host.earlier.in_hand());
  in_hand.sort_by_key(|call| call.started_at);

  Json(Health {
    ready: true,
    reason: None,
    version: bmo_pocket_plugin::VERSION.to_owned(),
    calls_in_hand: in_hand.len() as u64,
    in_hand,
  })
}

/// The paragraph on finding and using tools a session's system prompt carries (docs/toolbook.md, 「The rules a
/// prompt carries」), built into the host so the text served is the version's own.
pub const DISCIPLINE: &str = include_str!("../../deploy/guidance/tool-use.md");

async fn discipline() -> Response {
  ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], DISCIPLINE).into_response()
}

async fn namespaces(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  asked: Result<Query<NameQuery>, QueryRejection>,
) -> Result<Json<NamespacePage>, HostError> {
  let Query(asked) = asked.map_err(malformed)?;
  let grouped: Vec<(String, Vec<Entry>)> =
    by_namespace(caller.entries(&control.host)).into_iter().collect();
  let (page, more) = page_by_name(grouped, |(name, _)| name.clone(), asked.after.as_deref(), asked.limit)
    .map_err(HostError::MalformedRequest)?;
  let items = page.into_iter().map(|(name, held)| control.namespace(name, &held)).collect();

  Ok(Json(NamespacePage { items, more }))
}

async fn one_namespace(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(namespace): Path<String>,
) -> Result<Json<Namespace>, HostError> {
  let held = control.held_in(&caller, &namespace)?;

  Ok(Json(control.namespace(namespace, &held)))
}

async fn tool_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(namespace): Path<String>,
  asked: Result<Query<NameQuery>, QueryRejection>,
) -> Result<Json<ToolPage>, HostError> {
  let Query(asked) = asked.map_err(malformed)?;
  let members: Vec<Tool> = control.held_in(&caller, &namespace)?.iter().map(Entry::member).collect();
  let (items, more) = page_by_name(members, |tool| tool.name.clone(), asked.after.as_deref(), asked.limit)
    .map_err(HostError::MalformedRequest)?;

  Ok(Json(ToolPage { items, more }))
}

async fn one_tool(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path((namespace, name)): Path<(String, String)>,
) -> Result<Json<Tool>, HostError> {
  caller
    .entries(&control.host)
    .iter()
    .find(|entry| entry.namespace() == namespace && entry.name() == name)
    .map(|entry| Json(entry.member()))
    .ok_or(HostError::UnknownEntry(format!("{namespace}/{name}")))
}

// A call under the token's record, as a session's call is dispatched, entries for the system alone of its
// namespaces included; each refusal of the host's answered by its status, and the tool's own result as it answered
// it.
async fn tool_call(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  body: Bytes,
) -> Result<Json<ToolCall>, HostError> {
  let session = caller.session()?;
  let malformed_body = |why: serde_json::Error| HostError::MalformedRequest(why.to_string());
  let asked: Value = serde_json::from_slice(&body).map_err(malformed_body)?;

  let (found, called) = if asked.get("slot").is_some() {
    let SlotCallRequest { slot, input } = serde_json::from_value(asked).map_err(malformed_body)?;
    let found = match control.host.filling(session, &slot) {
      None => return Err(HostError::Unfilled(slot)),
      Some(Err(full)) => return Err(HostError::UnknownEntry(full)),
      Some(Ok(found)) => found,
    };
    let called = ToolCallRequest {
      namespace: found.namespace().to_owned(),
      name: found.name().to_owned(),
      input,
    };

    (found, called)
  } else {
    let called: ToolCallRequest = serde_json::from_value(asked).map_err(malformed_body)?;
    let full = format!("{}/{}", called.namespace, called.name);
    let Some(found) = control.host.find_full(session, &full, true) else {
      return Err(HostError::UnknownEntry(full));
    };

    (found, called)
  };

  call_found(&control, session, &found, called).await
}

// One entry found under a session's record called with the input asked: each refusal of the host's answered by its
// status, and the tool's own result as it answered it.
async fn call_found(
  control: &Control,
  session: &Session,
  found: &Entry,
  called: ToolCallRequest,
) -> Result<Json<ToolCall>, HostError> {
  let full = format!("{}/{}", called.namespace, called.name);
  let started = Instant::now();
  let answer = control.host.attempt(found, session, Value::Object(called.input)).await;
  let spent_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

  let result = match answer {
    Ok(result) => result,
    Err(Refusal::Misfit(why)) => return Err(HostError::ArgumentsMisfit(why)),
    Err(Refusal::Denied(why)) => return Err(HostError::GrantRefused(why)),
    Err(Refusal::Unheld(why)) => return Err(HostError::CapabilityRefused(why)),
    Err(Refusal::Withheld(why)) => return Err(HostError::Withheld(why)),
    Err(Refusal::Failed(why) | Refusal::Cancelled(why)) => return Err(HostError::ToolFailed(why)),
  };
  let result: ToolResult = serde_json::from_value(result)
    .map_err(|why| HostError::ToolFailed(format!("{full} answered what is not a tool result: {why}")))?;

  Ok(Json(ToolCall {
    namespace: called.namespace,
    name: called.name,
    result,
    spent_ms,
  }))
}

// What the placed tools' manifests say the run line of a name takes.
async fn line(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(name): Path<String>,
) -> Result<Json<Line>, HostError> {
  caller.issuer()?;

  Ok(Json(control.host.line(&name)))
}

// The personal tools with a screen the session reaches, each once, in order of name (docs/api.md, 「Personal
// screens」): a withheld app's tool and one whose entries the record's `entries` leaves out are reached by none.
fn screen_tools(host: &Host, session: &Session) -> Vec<Arc<crate::placed::PlacedTool>> {
  let mut tools: BTreeMap<String, Arc<crate::placed::PlacedTool>> = BTreeMap::new();

  for entry in host.reached(session) {
    if entry.tool.owner.is_some() && entry.tool.manifest.screen.is_some() {
      tools.entry(entry.tool.folder.clone()).or_insert_with(|| entry.tool.clone());
    }
  }

  tools.into_values().collect()
}

// The screen of the tool a path names, as the host's copy of it holds it; or why none stands there.
fn screen_of(
  host: &Host,
  session: &Session,
  tool: &str,
) -> Result<(Arc<crate::placed::PlacedTool>, ScreenFiles), HostError> {
  let found = screen_tools(host, session)
    .into_iter()
    .find(|placed| placed.folder == tool)
    .ok_or_else(|| HostError::UnknownScreen(format!("no screen of a personal tool {tool} is reached")))?;
  let files = read_screen(&found.dir, &found.folder)
    .map_err(|why| HostError::UnknownScreen(format!("the screen of {tool} does not read: {why}")))?;

  Ok((found, files))
}

// The screens of the session's owner's personal tools, as the host's copies hold them, and whether the runner the
// record names answered.
async fn screen_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
) -> Result<Json<ScreenPage>, HostError> {
  let session = caller.session()?;
  let mut items = Vec::new();

  for tool in screen_tools(&control.host, session) {
    match read_screen(&tool.dir, &tool.folder) {
      Ok(files) => items.push(screens::listed(&tool.folder, &tool.version(), &tool.manifest, files)),
      Err(why) => eprintln!("screens: {} of {:?} is left out: {why}", tool.folder, tool.owner),
    }
  }

  let reached = match (&session.runner, &session.owner_account) {
    (Some(runner), Some(owner)) => screens::runner_answers(runner, owner).await,
    _ => false,
  };

  Ok(Json(ScreenPage { items, reached }))
}

// One file of a screen, by the digest of its index and its path, read on the owner's machine and answered where its
// bytes are the ones the index names, kept for good.
async fn screen_file(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path((tool, digest, path)): Path<(String, String, String)>,
) -> Result<Response, HostError> {
  let session = caller.session()?;
  let (found, files) = screen_of(&control.host, session, &tool)?;

  if files.digest != digest {
    return Err(HostError::UnknownScreen(format!("the screen of {tool} stands under another digest")));
  }

  let Some(sha) = files.index.get(&path) else {
    return Err(HostError::UnknownScreen(format!("the screen of {tool} holds no file {path}")));
  };
  let (Some(runner), Some(owner)) = (&session.runner, &found.owner) else {
    return Err(HostError::RunnerUnreached("the session's record names no runner".to_owned()));
  };
  let bytes = screens::screen_file(runner, owner, &found.folder, &found.version(), &path, sha)
    .await
    .map_err(HostError::RunnerUnreached)?;

  Ok(
    (
      [
        (header::CONTENT_TYPE, HeaderValue::from_static(screens::media_type(&path))),
        (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable")),
      ],
      bytes,
    )
      .into_response(),
  )
}

// A call of one of a screen's own tool's entries, dispatched as a call on `POST /tool-calls` is.
async fn screen_call(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(tool): Path<String>,
  body: Bytes,
) -> Result<Json<ToolCall>, HostError> {
  let session = caller.session()?;
  let called: ScreenCallRequest =
    serde_json::from_slice(&body).map_err(|why| HostError::MalformedRequest(why.to_string()))?;
  let full = format!("{PERSONAL_NAMESPACE}/{}", called.name);
  let (screen, _) = screen_of(&control.host, session, &tool)?;
  let found = control
    .host
    .find_full(session, &full, false)
    .filter(|found| Arc::ptr_eq(&found.tool, &screen))
    .ok_or_else(|| HostError::UnknownEntry(full.clone()))?;
  let called = ToolCallRequest {
    namespace: PERSONAL_NAMESPACE.to_owned(),
    name: called.name,
    input: called.input,
  };

  call_found(&control, session, &found, called).await
}

// Whether the token's session may have an address read, and by which entry, as the call-back socket's claim is
// answered.
async fn claim(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  body: Bytes,
) -> Result<Json<Claim>, HostError> {
  let session = caller.session()?;
  let asked: ClaimRequest =
    serde_json::from_slice(&body).map_err(|why| HostError::MalformedRequest(why.to_string()))?;
  let refused = |reason: String| Claim {
    resource: asked.resource.clone(),
    granted: false,
    reason: Some(reason),
    namespace: None,
    tool_name: None,
    arguments: None,
  };

  Ok(Json(match control.host.claimant(session, &asked.resource).await {
    Claimant::Granted { entry, arguments } => Claim {
      resource: asked.resource.clone(),
      granted: true,
      reason: None,
      namespace: Some(entry.namespace().to_owned()),
      tool_name: Some(entry.name().to_owned()),
      arguments: Some(arguments),
    },
    Claimant::Ungranted { entry, why } => refused(format!("{} claims it, but {why}", entry.full_name())),
    Claimant::None => refused("no tool the session holds claims it".to_owned()),
  }))
}

async fn issue(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  body: Bytes,
) -> Result<(StatusCode, Json<ToolSession>), HostError> {
  if !matches!(caller, Caller::SlotIssuer) {
    caller.issuer()?;
  }

  let asked: SessionRequest = serde_json::from_slice(&body).map_err(|why| {
    eprintln!("mcp-host: a session record was refused: {why}");
    HostError::MalformedRecord(why.to_string())
  })?;
  if matches!(caller, Caller::SlotIssuer) {
    let narrow = SessionRequest {
      holder_name: asked.holder_name.clone(),
      slots: asked.slots.clone(),
      ttl_ms: asked.ttl_ms,
      ..SessionRequest::default()
    };

    if asked != narrow {
      return Err(HostError::SlotsAlone);
    }
  }
  // A unit calling under its key issues for a person only where it acts for them and they may hold a session.
  if let (Caller::Keyed(key), Some(account)) = (&caller, &asked.owner_account) {
    let person = subject_of(account).ok_or_else(|| {
      HostError::KeyNotHeld(format!("act for the account {account}, no person by number"))
    })?;
    let object = format!("pocket/session:{}", person.trim_start_matches("user:"));

    match control.host.account.admit(key, "member", &object, Some(&person)).await {
      Some(Admission::Held(_)) => {}
      Some(Admission::Unchecked(why)) => return Err(HostError::KeyUnchecked(why)),
      _ => return Err(refused_for(&control.host, key, &person).await),
    }
  }

  let session = asked.issued_at(crate::records::now_ms());
  let token = control
    .records
    .issue(session.clone())
    .map_err(|why| HostError::Unwritable(why.to_string()))?;

  Ok((StatusCode::CREATED, Json(ToolSession::issued(token, &session))))
}

async fn revoke(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(token): Path<String>,
) -> Result<StatusCode, HostError> {
  caller.issuer()?;

  let gone = control.records.revoke(&token).map_err(|why| HostError::Unwritable(why.to_string()))?;
  let gone = gone.ok_or(HostError::UnknownSession)?;

  gone.kept.close().await;
  Ok(StatusCode::NO_CONTENT)
}

// A tool session revoked by its record's id, by the issuer and no session: the way back for a session whose
// token is lost.
async fn revoke_record(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(id): Path<String>,
) -> Result<StatusCode, HostError> {
  caller.issuer()?;

  let gone = control.records.revoke_id(&id).map_err(|why| HostError::Unwritable(why.to_string()))?;
  let gone = gone.ok_or(HostError::UnknownSession)?;

  gone.kept.close().await;
  Ok(StatusCode::NO_CONTENT)
}

// The tool sessions standing, to the issuer and no session, told by their ids, holders, records and times;
// a holder's alone where one is named.
async fn tool_session_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  asked: Result<Query<SessionQuery>, QueryRejection>,
) -> Result<Json<SessionPage>, HostError> {
  caller.issuer()?;

  let Query(asked) = asked.map_err(malformed)?;
  let mut every: Vec<StandingSession> = control
    .records
    .standing()
    .iter()
    .filter(|(_, session)| asked.holder.as_ref().is_none_or(|holder| &session.holder_name == holder))
    .map(|(id, session)| StandingSession::of(&id.0, session, control.records.connected(id)))
    .collect();

  every.sort_by(|left, right| {
    (left.created_at, &left.holder_name).cmp(&(right.created_at, &right.holder_name))
  });

  let issued = |one: &StandingSession| i64::try_from(one.created_at).unwrap_or(i64::MAX);
  let (items, more) =
    page_by_time(every, issued, asked.after, asked.limit).map_err(HostError::MalformedRequest)?;

  Ok(Json(SessionPage { items, more }))
}

// One standing tool session by its token, to the issuer and no session, with the servers its clients
// reached.
async fn one_tool_session(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  Path(token): Path<String>,
) -> Result<Json<StandingSession>, HostError> {
  caller.issuer()?;

  let (id, session) = control.records.get(&token).ok_or(HostError::UnknownSession)?;

  Ok(Json(StandingSession::of(&id.0, &session, control.records.connected(&id))))
}

// The external servers the host read a registration of, to the issuer and no session, listed or not.
async fn server_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  asked: Result<Query<NameQuery>, QueryRejection>,
) -> Result<Json<ServerPage>, HostError> {
  caller.issuer()?;

  let Query(asked) = asked.map_err(malformed)?;
  let every: Vec<Server> = control.host.placed.externals.every().iter().map(|link| link.server()).collect();
  let (items, more) =
    page_by_name(every, |server| server.name.clone(), asked.after.as_deref(), asked.limit)
      .map_err(HostError::MalformedRequest)?;

  Ok(Json(ServerPage { items, more }))
}

async fn schedule_page(
  State(control): State<Control>,
  Extension(caller): Extension<Caller>,
  asked: Result<Query<TimeQuery>, QueryRejection>,
) -> Result<Json<SchedulePage>, HostError> {
  let Query(asked) = asked.map_err(malformed)?;
  let now = crate::records::now_ms() as i64;
  let mut every: Vec<(Schedule, usize)> = Vec::new();

  for entry in caller.entries(&control.host) {
    for (at, state) in control.schedules.of(&entry, now).into_iter().enumerate() {
      let Some(next_at) = state.next_at else {
        continue;
      };

      every.push((
        Schedule {
          namespace: entry.namespace().to_owned(),
          tool_name: entry.name().to_owned(),
          cron: state.cron,
          arguments: state.arguments,
          next_at,
          last_at: state.last_at,
          last_error: state.last_error,
          running: state.running,
        },
        at,
      ));
    }
  }

  every.sort_by(|(left, left_at), (right, right_at)| {
    (left.next_at, &left.namespace, &left.tool_name, left_at).cmp(&(
      right.next_at,
      &right.namespace,
      &right.tool_name,
      right_at,
    ))
  });

  let (page, more) = page_by_time(every, |(schedule, _)| schedule.next_at, asked.after, asked.limit)
    .map_err(HostError::MalformedRequest)?;

  Ok(Json(SchedulePage {
    items: page.into_iter().map(|(schedule, _)| schedule).collect(),
    more,
  }))
}

async fn unknown_route(uri: Uri) -> HostError {
  HostError::UnknownRoute(uri.path().to_owned())
}

async fn method_not_allowed() -> HostError {
  HostError::MethodNotAllowed
}

/// The control socket, each route behind the issuer token, a tool session's or a unit's key: health; the
/// discipline; the event stream; the namespaces, one of them, a namespace's tools and one tool; a call and
/// a claim under a tool session; the tool sessions standing, one read, one issued and one revoked; the
/// external servers; the schedules; and a call kept or in hand cancelled. Any other path or method is refused in the common error shape.
pub fn control(
  records: Arc<Records>,
  host: Arc<Host>,
  schedules: Arc<Schedules>,
  calls: Arc<AsyncCalls>,
  issuer: String,
) -> Router {
  let catalogue = catalogue::routes(records.clone(), host.clone(), &issuer);
  let gate = (records.clone(), Arc::<str>::from(issuer), host.clone());
  let state = Control {
    records,
    host,
    schedules,
    calls,
  };

  Router::new()
    .route("/health", get(health))
    .route("/discipline", get(discipline))
    .route("/events", get(events))
    .route("/namespaces", get(namespaces))
    .route("/namespaces/{namespace}", get(one_namespace))
    .route("/namespaces/{namespace}/tools", get(tool_page))
    .route("/namespaces/{namespace}/tools/{toolName}", get(one_tool))
    .route("/tool-calls", post(tool_call))
    .route("/claims", post(claim))
    .route("/lines/{line}", get(line))
    .route("/screens", get(screen_page))
    .route("/screens/{tool}/calls", post(screen_call))
    .route("/screens/{tool}/{digest}/{*path}", get(screen_file))
    .route("/tool-sessions", get(tool_session_page).post(issue))
    .route("/tool-sessions/{token}", get(one_tool_session).delete(revoke))
    .route("/tool-session-records/{id}", delete(revoke_record))
    .route("/servers", get(server_page))
    .route("/schedules", get(schedule_page))
    .route("/uses", get(use_page))
    .route("/uses/{id}/cancel", post(cancel_use))
    .route("/calls/{id}/cancel", post(cancel_call))
    .route("/item-receiver", put(catalogue::item_receiver))
    .fallback(unknown_route)
    .method_not_allowed_fallback(method_not_allowed)
    .layer(middleware::from_fn_with_state(gate, authorise_control))
    .with_state(state)
    .merge(catalogue)
}
