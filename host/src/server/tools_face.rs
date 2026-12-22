//! The tools face: the namespaces, the toolbook and the asynchronous calls on the loopback port.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Request, State};
use axum::http::Uri;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use bmo_tool::Session;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::Value;

use super::{authorise, authorise_where_named};
use crate::async_calls::{self, Asked, AsyncCalls};
use crate::error::HostError;
use crate::handler::{Handler, Host};
use crate::records::{Reach, Records};
use crate::toolbook::{TOOLBOOK, Toolbook};

async fn unknown_namespace(uri: Uri) -> HostError {
  HostError::UnknownNamespace(uri.path().trim_start_matches("/mcp/").to_owned())
}

// How every server the host serves speaks: stateless, each answer one JSON body.
fn stateless() -> StreamableHttpServerConfig {
  let mut config = StreamableHttpServerConfig::default();

  config.legacy_session_mode = false;
  config.json_response = true;
  config.sse_keep_alive = None;
  config
}

// One request on a namespace's path, served where a placed manifest declares that namespace as the catalogue stands
// at the request and the session's record names it, and answered 404 otherwise.
async fn namespace(
  State(tools): State<Tools>,
  Path(namespace): Path<String>,
  request: Request,
) -> Response {
  let named = request
    .extensions()
    .get::<Arc<Session>>()
    .is_some_and(|session| session.uses(&namespace));

  if !named || !tools.host.namespaces().contains(&namespace) {
    return HostError::UnknownNamespace(namespace).into_response();
  }

  let host = tools.host.clone();
  let service = StreamableHttpService::new(
    move || {
      Ok(Handler {
        namespace: namespace.clone(),
        host: host.clone(),
      })
    },
    Arc::new(NeverSessionManager::default()),
    stateless(),
  );

  service.handle(request).await.map(Body::new)
}

/// What the tools face stands on: the host it asks, and the calls it keeps for its sessions.
#[derive(Clone)]
pub struct Tools {
  host: Arc<Host>,
  calls: Arc<AsyncCalls>,
}

/// The namespaces, each at `/mcp/<namespace>`, the toolbook at `/mcp/toolbook`, and the asynchronous calls at
/// `/use`, served as streamable HTTP with no session kept: every request stands alone and is known by its token,
/// but for a toolbook request carrying none, which is read with no session.
pub fn tools(records: Arc<Records>, host: Arc<Host>, calls: Arc<AsyncCalls>) -> Router {
  let book = host.clone();
  let toolbook = StreamableHttpService::new(
    move || Ok(Toolbook { host: book.clone() }),
    Arc::new(NeverSessionManager::default()),
    stateless(),
  );
  let read_where_named = Router::new()
    .route_service(&format!("/mcp/{TOOLBOOK}"), toolbook)
    .layer(middleware::from_fn_with_state((records.clone(), host.clone()), authorise_where_named));

  Router::new()
    .route("/mcp/{namespace}", any(namespace))
    .route("/use", post(start_call).get(list_calls))
    .route("/use/{id}", get(one_call))
    .with_state(Tools {
      host: host.clone(),
      calls,
    })
    .fallback(unknown_namespace)
    .layer(middleware::from_fn_with_state((records, host), authorise))
    .merge(read_where_named)
}

// A session's call asked to be run by the host: its id and state answered once it is under way.
async fn start_call(
  State(tools): State<Tools>,
  Extension(reach): Extension<Reach>,
  Extension(session): Extension<Arc<Session>>,
  body: Bytes,
) -> Result<Json<Value>, HostError> {
  let asked: Asked =
    serde_json::from_slice(&body).map_err(|why| HostError::MalformedRequest(why.to_string()))?;

  Ok(Json(tools.calls.start(tools.host.clone(), session, reach.id.0.clone(), asked).await?))
}

// Every call the token's session keeps, oldest first.
async fn list_calls(State(tools): State<Tools>, Extension(reach): Extension<Reach>) -> Json<Value> {
  let calls: Vec<Value> =
    tools.calls.list().into_iter().filter(|call| held_by(call, &reach.id.0)).collect();

  Json(async_calls::page(calls))
}

// One call the token's session keeps, as it stands.
async fn one_call(
  State(tools): State<Tools>,
  Extension(reach): Extension<Reach>,
  Path(id): Path<String>,
) -> Result<Json<Value>, HostError> {
  match tools.calls.one(&id).filter(|call| held_by(call, &reach.id.0)) {
    Some(call) => Ok(Json(call)),
    None => Err(HostError::UnknownCall(id)),
  }
}

// Whether a call was asked under the session the request's token names: the same session alone reads it back.
fn held_by(call: &Value, session: &str) -> bool {
  call["session"].as_str() == Some(session)
}
