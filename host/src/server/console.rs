//! The console face: the screen's bundle and the control socket's reads under the console's guard
//! (docs/api.md, 「The console face」).

use std::sync::Arc;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bmo_console_face::ConsoleFace;
use serde_json::Value;

use super::catalogue;
use super::{
  Caller, Control, bearer, cancel_use, keyed, malformed, mark_taken, method_not_allowed, namespaces,
  one_namespace, one_tool, refused_for, relation_for, schedule_page, server_page, tool_page,
  tool_session_page, unknown_route, use_page,
};
use crate::account::subject_of;
use crate::async_calls::AsyncCalls;
use crate::catalogue::succession;
use crate::error::HostError;
use crate::handler::Host;
use crate::records::Records;
use crate::schedule::Schedules;

/// What the console face stands on beside the control socket's reads: the console token, and the face bmo-chat's
/// crate built from the host's declaration and its bundle.
pub struct Screen {
  pub token: String,
  pub face: ConsoleFace,
}

// The host's own guard of the routes it lays under the console face: the console token reaches them, as does the key of
// a unit the account service says views the host for a read or edits it for the cancel, and they are answered as the
// issuer's. A removal under a key is asked of the person the console relays, who must hold `admin` on the host where
// the unit acts for them. The answer to a key let in, and a refusal that is the person's, say the key was taken.
async fn authorise_console(
  State((token, host)): State<(Arc<str>, Arc<Host>)>,
  mut request: Request,
  next: Next,
) -> Response {
  let Some(given) = bearer(&request) else {
    return HostError::NoToken.into_response();
  };

  if given == &*token {
    request.extensions_mut().insert(Caller::Issuer);
    return next.run(request).await;
  }

  let asked = if request.method() == http::Method::DELETE {
    let person = request
      .headers()
      .get(bmo_console_face::OWNER_KEY_HEADER)
      .and_then(|value| value.to_str().ok())
      .and_then(subject_of);

    match person {
      Some(person) => match keyed(&host, given, "admin", Some(&person)).await {
        Err(HostError::KeyNotHeld(_)) => Err(refused_for(&host, given, &person).await),
        asked => asked,
      },
      None => Err(HostError::KeyNotHeld("admin, for a person the console names by number".to_owned())),
    }
  } else {
    keyed(&host, given, relation_for(request.method()), None).await
  };

  match asked {
    Ok(caller) => {
      request.extensions_mut().insert(caller);
      mark_taken(next.run(request).await)
    }
    Err(HostError::UnknownToken) => HostError::NotTheConsole.into_response(),
    Err(refusal @ HostError::PersonNotHeld(_)) => mark_taken(refusal.into_response()),
    Err(refusal) => refusal.into_response(),
  }
}

// The face's own routes admit a caller themselves and refuse one they do not with 401, so any other answer to a key
// was given after it was taken.
async fn mark_face(State(token): State<Arc<str>>, request: Request, next: Next) -> Response {
  let key = bearer(&request).is_some_and(|given| given != &*token);
  let answer = next.run(request).await;

  if key && answer.status() != http::StatusCode::UNAUTHORIZED {
    mark_taken(answer)
  } else {
    answer
  }
}

/// The company a unit's removal names.
#[derive(serde::Deserialize)]
struct UnitRemovalQuery {
  company: Option<String>,
}

// The data root the registry stands under, and the id the path names (docs/api.md, 「The console face」).
fn removal_ground<'a>(
  control: &Control,
  given: &'a str,
) -> Result<(std::path::PathBuf, &'a str), HostError> {
  let id = crate::removal::id(given).ok_or_else(|| {
    HostError::MalformedRequest(format!("{given:?} is no account's, unit's or company's id"))
  })?;
  let root = control
    .host
    .placed
    .registry
    .as_ref()
    .and_then(|registry| registry.data_root())
    .ok_or_else(|| HostError::Unremoved("the host serves no registry".to_owned()))?;
  Ok((root.to_path_buf(), id))
}

async fn account_removal(
  State(control): State<Control>,
  Path(account): Path<String>,
) -> Result<Json<Value>, HostError> {
  let (root, account) = removal_ground(&control, &account)?;
  Ok(Json(serde_json::json!({ "counts": crate::removal::account_held(&root, account) })))
}

async fn remove_account(
  State(control): State<Control>,
  Path(account): Path<String>,
) -> Result<Json<Value>, HostError> {
  let (root, account) = removal_ground(&control, &account)?;
  succession::pass_deleted(&control.host.account, &root, account)
    .await
    .map_err(HostError::Unremoved)?;
  let removed = crate::removal::remove_account(&root, account).map_err(HostError::Unremoved)?;
  Ok(Json(serde_json::json!({ "removed": removed })))
}

async fn unit_removal(
  State(control): State<Control>,
  Path(unit): Path<String>,
  asked: Result<Query<UnitRemovalQuery>, QueryRejection>,
) -> Result<Json<Value>, HostError> {
  let Query(asked) = asked.map_err(malformed)?;
  let (root, unit) = removal_ground(&control, &unit)?;
  let counts =
    crate::removal::unit_held(&root, unit, asked.company.as_deref()).map_err(HostError::Unremoved)?;
  Ok(Json(serde_json::json!({ "counts": counts })))
}

async fn remove_unit(
  State(control): State<Control>,
  Path(unit): Path<String>,
  asked: Result<Query<UnitRemovalQuery>, QueryRejection>,
) -> Result<Json<Value>, HostError> {
  let Query(asked) = asked.map_err(malformed)?;
  let (root, unit) = removal_ground(&control, &unit)?;
  let removed =
    crate::removal::remove_unit(&root, unit, asked.company.as_deref()).map_err(HostError::Unremoved)?;
  Ok(Json(serde_json::json!({ "removed": removed })))
}

/// The console face: the manifest and the bundle's files as the crate answers them, and the control socket's reads,
/// as the issuer is answered them, under the crate's screens' guard and the console token or a unit's key.
/// Any other path or method is refused in the common error shape.
pub fn console(
  records: Arc<Records>,
  host: Arc<Host>,
  schedules: Arc<Schedules>,
  calls: Arc<AsyncCalls>,
  screen: Screen,
) -> Router {
  let shared = catalogue::routes(records.clone(), host.clone(), &screen.token);
  let gate = host.clone();
  let token = Arc::<str>::from(screen.token);
  let face = screen
    .face
    .router()
    .route_layer(middleware::from_fn_with_state(token.clone(), mark_face));
  let state = Control {
    records,
    host,
    schedules,
    calls,
  };
  let reads = Router::new()
    .route("/namespaces", get(namespaces))
    .route("/namespaces/{namespace}", get(one_namespace))
    .route("/namespaces/{namespace}/tools", get(tool_page))
    .route("/namespaces/{namespace}/tools/{toolName}", get(one_tool))
    .route("/schedules", get(schedule_page))
    .route("/tool-sessions", get(tool_session_page))
    .route("/servers", get(server_page))
    .route("/uses", get(use_page))
    .route("/uses/{id}/cancel", post(cancel_use))
    .route("/accounts/{account}/removal", get(account_removal))
    .route("/accounts/{account}", axum::routing::delete(remove_account))
    .route("/org-units/{unit}/removal", get(unit_removal))
    .route("/org-units/{unit}", axum::routing::delete(remove_unit));

  screen
    .face
    .guard_screens(reads)
    .route_layer(middleware::from_fn_with_state((token, gate), authorise_console))
    .merge(face)
    .fallback(unknown_route)
    .method_not_allowed_fallback(method_not_allowed)
    .with_state(state)
    .merge(shared)
}
