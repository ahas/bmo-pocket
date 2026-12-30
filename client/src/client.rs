//! One call per route of the control socket (docs/api.md, 「The control socket」), each made with the client's
//! bearer token and answering the route's body, or the host's refusal as it answered it.

use std::io;
use std::path::{Path, PathBuf};

use bmo_tool::SessionRequest;
use http::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;
use url::Url;

use crate::error::WireError;
use crate::transport::{Reply, request, request_with};
use crate::wire::catalogue::{CatalogueHandover, CatalogueHandoverAnswer, ItemReceiver};
use crate::wire::{
  Claim, ClaimRequest, EventPage, EventQuery, Health, Line, NameQuery, Namespace, NamespacePage,
  SchedulePage, ServerPage, SessionPage, SessionQuery, StandingSession, TimeQuery, Tool, ToolCall,
  ToolCallRequest, ToolPage, ToolSession,
};

/// Why a call answered no body of its route.
#[derive(Debug, Error)]
pub enum Failure {
  /// The socket could not be reached at all: the host is not running, or not yet.
  #[error("the control socket could not be reached: {0}")]
  Unreachable(io::Error),
  /// The host refused or failed, as its error answer says.
  #[error("the host answered {status}: {} ({})", .error.error, .error.code.as_str())]
  Refused { status: StatusCode, error: WireError },
  /// The host answered what this client does not read.
  #[error("the host answered {status} with what does not read: {why}")]
  Unreadable { status: StatusCode, why: String },
}

/// The control socket's path where nothing names another: `BMO_MCP_HOST_SOCKET`, or `bmo/mcp-host.sock` under
/// the user's runtime directory; why where neither `BMO_MCP_HOST_SOCKET` nor `XDG_RUNTIME_DIR` is set.
pub fn default_socket() -> Result<PathBuf, String> {
  let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);

  set("BMO_MCP_HOST_SOCKET")
    .or_else(|| set("XDG_RUNTIME_DIR").map(|dir| dir.join("bmo/mcp-host.sock")))
    .ok_or_else(|| "no control socket: neither BMO_MCP_HOST_SOCKET nor XDG_RUNTIME_DIR is set".to_owned())
}

/// The tool host's control socket, asked with one bearer: a unit's key, the issuer's token or a tool session's, and
/// once more with an old token where the host refuses the first. Where a route below says the issuer's
/// token, a unit's key holding the relation on the host counts as it does.
#[derive(Clone, Debug)]
pub struct Pocket {
  socket: PathBuf,
  token: String,
  fallback: Option<String>,
}

// A route's path and query, its segments encoded.
fn route(segments: &[&str], query: &[(&str, String)]) -> String {
  let mut url = Url::parse("http://localhost/").expect("a fixed base address reads");

  if let Ok(mut path) = url.path_segments_mut() {
    path.clear().extend(segments);
  }

  if !query.is_empty() {
    url.query_pairs_mut().extend_pairs(query);
  }

  url[url::Position::BeforePath..].to_owned()
}

// The query a page is asked with: its cursor and its limit, where given.
fn paged(after: Option<String>, limit: Option<u32>) -> Vec<(&'static str, String)> {
  [("after", after), ("limit", limit.map(|limit| limit.to_string()))]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect()
}

// What a reply reads as where its status is the one the route succeeds with.
fn body<T: DeserializeOwned>(reply: Reply, success: StatusCode) -> Result<T, Failure> {
  let status = reply.status;

  if status != success {
    return Err(refusal(&reply));
  }

  serde_json::from_slice(&reply.body).map_err(|why| Failure::Unreadable {
    status,
    why: why.to_string(),
  })
}

fn refusal(reply: &Reply) -> Failure {
  match serde_json::from_slice::<WireError>(&reply.body) {
    Ok(error) => Failure::Refused {
      status: reply.status,
      error,
    },
    Err(why) => Failure::Unreadable {
      status: reply.status,
      why: format!("no error answer: {why}"),
    },
  }
}

fn json<T: serde::Serialize>(value: &T) -> Result<Value, Failure> {
  serde_json::to_value(value).map_err(|why| Failure::Unreadable {
    status: StatusCode::OK,
    why: format!("the request does not write: {why}"),
  })
}

impl Pocket {
  /// The control socket at this path, asked with this token.
  pub fn at(socket: impl Into<PathBuf>, token: impl Into<String>) -> Self {
    Self {
      socket: socket.into(),
      token: token.into(),
      fallback: None,
    }
  }

  /// The same client, its request made once more under `token` where the host answers 401 or 403 to the first: the
  /// old token of a host that takes no key. None, or an empty one, leaves a refusal to stand.
  #[must_use]
  pub fn with_fallback(mut self, token: Option<String>) -> Self {
    self.fallback = token.filter(|token| !token.is_empty());
    self
  }

  /// The control socket at its default path, asked with this token; why where no default path can be named.
  pub fn standing(token: impl Into<String>) -> Result<Self, String> {
    Ok(Self::at(default_socket()?, token))
  }

  pub fn socket(&self) -> &Path {
    &self.socket
  }

  /// One request on the socket, its answer as it came.
  pub async fn ask(&self, method: Method, path: &str, sent: Option<&Value>) -> Result<Reply, Failure> {
    let under = |token| request(&self.socket, method.clone(), path, Some(token), sent);
    let reply = under(self.token.as_str()).await.map_err(Failure::Unreachable)?;

    match &self.fallback {
      Some(old) if matches!(reply.status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
        under(old.as_str()).await.map_err(Failure::Unreachable)
      }
      _ => Ok(reply),
    }
  }

  /// `GET /health`: whether the host is ready, and its version.
  pub async fn health(&self) -> Result<Health, Failure> {
    body(self.ask(Method::GET, "/health", None).await?, StatusCode::OK)
  }

  /// `POST /calls/{id}/cancel`: one call in hand ended, its caller answered that it was cancelled, with the
  /// issuer's token.
  pub async fn cancel_call(
    &self,
    id: &str,
    reason: Option<&str>,
  ) -> Result<crate::wire::CallInHand, Failure> {
    let asked = json(&crate::wire::CancelRequest {
      reason: reason.map(str::to_owned),
    })?;
    let path = route(&["calls", id, "cancel"], &[]);

    body(self.ask(Method::POST, &path, Some(&asked)).await?, StatusCode::OK)
  }

  /// `GET /discipline`: the paragraph on finding and using tools that a session's system prompt carries.
  pub async fn discipline(&self) -> Result<String, Failure> {
    let reply = self.ask(Method::GET, "/discipline", None).await?;

    if reply.status != StatusCode::OK {
      return Err(refusal(&reply));
    }

    String::from_utf8(reply.body.to_vec()).map_err(|why| Failure::Unreadable {
      status: reply.status,
      why: why.to_string(),
    })
  }

  /// `GET /namespaces`: a page of the namespaces the token sees, in order of name.
  pub async fn namespaces(&self, page: &NameQuery) -> Result<NamespacePage, Failure> {
    let query = paged(page.after.clone(), page.limit);

    body(self.ask(Method::GET, &route(&["namespaces"], &query), None).await?, StatusCode::OK)
  }

  /// Every namespace the token sees, in order of name: `GET /namespaces` read page by page, `limit` to a page.
  pub async fn every_namespace(&self, limit: Option<u32>) -> Result<Vec<Namespace>, Failure> {
    let mut found: Vec<Namespace> = Vec::new();
    let mut after = None;

    loop {
      let page = self.namespaces(&NameQuery { after, limit }).await?;

      after = page.items.last().map(|namespace| namespace.name.clone());
      found.extend(page.items);

      if !page.more || after.is_none() {
        return Ok(found);
      }
    }
  }

  /// `GET /lines/{line}`: what the placed tools say the run line of this name takes, asked as the issuer.
  pub async fn line(&self, name: &str) -> Result<Line, Failure> {
    body(self.ask(Method::GET, &route(&["lines", name], &[]), None).await?, StatusCode::OK)
  }

  /// `GET /namespaces/{namespace}`: one namespace and its facts.
  pub async fn namespace(&self, namespace: &str) -> Result<Namespace, Failure> {
    body(
      self.ask(Method::GET, &route(&["namespaces", namespace], &[]), None).await?,
      StatusCode::OK,
    )
  }

  /// `GET /namespaces/{namespace}/tools`: a page of one namespace's tools the token sees, in order of name.
  pub async fn tools(&self, namespace: &str, page: &NameQuery) -> Result<ToolPage, Failure> {
    let query = paged(page.after.clone(), page.limit);
    let path = route(&["namespaces", namespace, "tools"], &query);

    body(self.ask(Method::GET, &path, None).await?, StatusCode::OK)
  }

  /// Every tool of one namespace the token sees, in order of name: its pages read one by one, `limit` to a page.
  pub async fn every_tool(&self, namespace: &str, limit: Option<u32>) -> Result<Vec<Tool>, Failure> {
    let mut found: Vec<Tool> = Vec::new();
    let mut after = None;

    loop {
      let page = self.tools(namespace, &NameQuery { after, limit }).await?;

      after = page.items.last().map(|tool| tool.name.clone());
      found.extend(page.items);

      if !page.more || after.is_none() {
        return Ok(found);
      }
    }
  }

  /// `GET /namespaces/{namespace}/tools/{toolName}`: one tool.
  pub async fn tool(&self, namespace: &str, tool_name: &str) -> Result<Tool, Failure> {
    let path = route(&["namespaces", namespace, "tools", tool_name], &[]);

    body(self.ask(Method::GET, &path, None).await?, StatusCode::OK)
  }

  /// `POST /tool-calls`: one tool called under the token's session.
  pub async fn call(&self, call: &ToolCallRequest) -> Result<ToolCall, Failure> {
    body(self.ask(Method::POST, "/tool-calls", Some(&json(call)?)).await?, StatusCode::OK)
  }

  /// `POST /claims`: whether the token's session may have an address read, and by which entry.
  pub async fn claim(&self, resource: &str) -> Result<Claim, Failure> {
    let asked = json(&ClaimRequest {
      resource: resource.to_owned(),
    })?;

    body(self.ask(Method::POST, "/claims", Some(&asked)).await?, StatusCode::OK)
  }

  /// `POST /tool-sessions`: a tool session issued, with the issuer's token.
  pub async fn issue(&self, session: &SessionRequest) -> Result<ToolSession, Failure> {
    body(
      self.ask(Method::POST, "/tool-sessions", Some(&json(session)?)).await?,
      StatusCode::CREATED,
    )
  }

  /// `DELETE /tool-sessions/{token}`: a tool session revoked, with the issuer's token, and what its tools kept
  /// ended.
  pub async fn revoke(&self, token: &str) -> Result<(), Failure> {
    self.deleted(&route(&["tool-sessions", token], &[])).await
  }

  /// `DELETE /tool-session-records/{id}`: the tool session the record id names revoked, with the issuer's token,
  /// and what its tools kept ended.
  pub async fn revoke_record(&self, id: &str) -> Result<(), Failure> {
    self.deleted(&route(&["tool-session-records", id], &[])).await
  }

  /// `PUT /item-receiver`: the receiver the host places items into, with the issuer's token.
  pub async fn set_item_receiver(&self, receiver: &ItemReceiver) -> Result<(), Failure> {
    let reply = self.ask(Method::PUT, "/item-receiver", Some(&json(receiver)?)).await?;

    match reply.status {
      StatusCode::NO_CONTENT => Ok(()),
      _ => Err(refusal(&reply)),
    }
  }

  /// `PUT /catalogue-handover`: the catalogue's origins and list setting handed to the host, with the issuer's
  /// token.
  pub async fn hand_over_catalogue(
    &self,
    handover: &CatalogueHandover,
  ) -> Result<CatalogueHandoverAnswer, Failure> {
    let reply = self.ask(Method::PUT, "/catalogue-handover", Some(&json(handover)?)).await?;

    body(reply, StatusCode::OK)
  }

  // A `DELETE` the host answers with no body.
  async fn deleted(&self, path: &str) -> Result<(), Failure> {
    let reply = self.ask(Method::DELETE, path, None).await?;

    match reply.status {
      StatusCode::NO_CONTENT => Ok(()),
      _ => Err(refusal(&reply)),
    }
  }

  /// `GET /tool-sessions`: a page of the tool sessions standing, in order of when each was issued, with the
  /// issuer's token.
  pub async fn tool_sessions(&self, page: &SessionQuery) -> Result<SessionPage, Failure> {
    let mut query = paged(page.after.map(|after| after.to_string()), page.limit);

    if let Some(holder) = &page.holder {
      query.push(("holder", holder.clone()));
    }

    body(self.ask(Method::GET, &route(&["tool-sessions"], &query), None).await?, StatusCode::OK)
  }

  /// `GET /tool-sessions/{token}`: the standing session the token names, with the servers its clients reached,
  /// with the issuer's token.
  pub async fn tool_session(&self, token: &str) -> Result<StandingSession, Failure> {
    body(
      self.ask(Method::GET, &route(&["tool-sessions", token], &[]), None).await?,
      StatusCode::OK,
    )
  }

  /// `GET /events` with `Accept: application/json`: a page of the events held after the cursor, in order of
  /// number, with the issuer's token. The stream itself is read as server-sent events on the same route.
  pub async fn events(&self, page: &EventQuery) -> Result<EventPage, Failure> {
    let mut query = paged(page.after.map(|after| after.to_string()), page.limit);

    if let Some(kinds) = &page.kinds {
      query.push(("kinds", kinds.clone()));
    }

    let path = route(&["events"], &query);
    let reply = request_with(
      &self.socket,
      Method::GET,
      &path,
      Some(&self.token),
      None,
      &[("accept", "application/json")],
    )
    .await
    .map_err(Failure::Unreachable)?;

    body(reply, StatusCode::OK)
  }

  /// `GET /servers`: a page of the external servers registered, in order of name, with the issuer's token.
  pub async fn servers(&self, page: &NameQuery) -> Result<ServerPage, Failure> {
    let query = paged(page.after.clone(), page.limit);

    body(self.ask(Method::GET, &route(&["servers"], &query), None).await?, StatusCode::OK)
  }

  /// `GET /schedules`: a page of the schedules the token sees, in order of when each is next due.
  pub async fn schedules(&self, page: &TimeQuery) -> Result<SchedulePage, Failure> {
    let query = paged(page.after.map(|after| after.to_string()), page.limit);

    body(self.ask(Method::GET, &route(&["schedules"], &query), None).await?, StatusCode::OK)
  }
}
