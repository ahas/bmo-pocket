//! What the host refuses and fails with over HTTP, on either face: a non-2xx status and the common error body of
//! `code` and `error` (docs/api.md, 「Error codes」), each case the host names answered with its code.

use axum::Json;
use axum::response::{IntoResponse, Response};
use bmo_pocket_client::{ErrorCode, WireError};
use thiserror::Error;

/// Left on an answer that refuses a unit's key for what it holds.
#[derive(Clone, Copy)]
pub(crate) struct KeyRefused;

#[derive(Debug, Error)]
pub enum HostError {
  /// No bearer token came with the request.
  #[error("a bearer token is required")]
  NoToken,
  /// The token is neither the issuer's, a tool session's nor a unit's key: never issued, revoked, or past
  /// its `expiresAt`.
  #[error("the token names no session")]
  UnknownToken,
  /// A tool session's token on a route the issuer takes: the issuer token's, or a unit's key.
  #[error(
    "a tool session's token does not issue, revoke or list tool sessions, list the external servers or the kept \
     calls, or read the event stream: the issuer token or a unit's key does"
  )]
  IssuerOnly,
  /// The issuer token on a route a tool session's token alone takes.
  #[error("a call or a claim is made under a tool session's token")]
  SessionOnly,
  /// The token sees no entry under the namespace.
  #[error("no entry the token sees is declared under the namespace `{0}`")]
  UnknownNamespace(String),
  /// No tool of that full name the token sees.
  #[error("Tool {0} not found")]
  UnknownEntry(String),
  /// No placed tool fills the slot.
  #[error("nothing fills the slot `{0}`")]
  Unfilled(String),
  /// A key that may only issue records of slots asked for more.
  #[error("a key that holds slots alone issues a record of holderName, slots and ttlMs alone")]
  SlotsAlone,
  /// No screen, digest or file of a personal tool's screen the token's session reaches stands at the path.
  #[error("{0}")]
  UnknownScreen(String),
  /// The owner's runner could not be reached, did not answer a screen's file, or answered other bytes.
  #[error("{0}")]
  RunnerUnreached(String),
  /// No call of that id: no asynchronous call asked under the token's session or kept, and none in hand.
  #[error("call {0} not found")]
  UnknownCall(String),
  /// The stopping host holding a call did not do what it was asked of it; the sentence says why.
  #[error("{0}")]
  HostUnreached(String),
  /// The token names no tool session.
  #[error("no tool session stands under that token")]
  UnknownSession,
  /// A key whose unit does not hold the relation the call asks, or that no unit has.
  #[error("the key's unit does not hold the relation `{0}` on the host")]
  KeyNotHeld(String),
  /// A person a unit's key acts for who may not have what the call asks for them.
  #[error("the person `{0}` does not hold what the call asks")]
  PersonNotHeld(String),
  /// A key the account service could not be asked of, so nothing is held.
  #[error("the key could not be checked: {0}")]
  KeyUnchecked(String),
  /// A token on the console face that is neither the console token nor a unit's key.
  #[error("the console face takes the console token or the key of a unit that views the host")]
  NotTheConsole,
  /// What was handed to be issued cannot be a session record.
  #[error("the session record is malformed: {0}")]
  MalformedRecord(String),
  /// A body or a query that does not read as the route takes it.
  #[error("the request is malformed: {0}")]
  MalformedRequest(String),
  /// The arguments do not fit the entry's schema; the sentence is the dispatch's own.
  #[error("{0}")]
  ArgumentsMisfit(String),
  /// The session's grants do not hold the entry's grant; the sentence names it.
  #[error("{0}")]
  GrantRefused(String),
  /// The tool's service holds no row for a capability the call needs, or the account service did not answer, so
  /// none is held; the sentence says which.
  #[error("{0}")]
  CapabilityRefused(String),
  /// The entry's app is one the session's record withholds; the sentence says so.
  #[error("{0}")]
  Withheld(String),
  /// The tool failed before it answered a tool result; the sentence names how.
  #[error("{0}")]
  ToolFailed(String),
  /// The host could not keep or take back a record on disk.
  #[error("the session record could not be written: {0}")]
  Unwritable(String),
  /// What an account or a company deleted for good kept could not be taken.
  #[error("the removal could not be finished: {0}")]
  Unremoved(String),
  /// A cursor of the event stream older than the window held, or one of an earlier run.
  #[error(
    "the event {after} is no longer held: the events held follow {floor}; read the namespaces again and subscribe \
     with no cursor"
  )]
  Gone { after: i64, floor: i64 },
  /// A path the control socket does not serve.
  #[error("no route `{0}`")]
  UnknownRoute(String),
  /// A method a served path does not take.
  #[error("the path does not take this method")]
  MethodNotAllowed,
}

impl HostError {
  pub fn code(&self) -> ErrorCode {
    match self {
      Self::NoToken | Self::UnknownToken | Self::NotTheConsole | Self::KeyUnchecked(_) => {
        ErrorCode::Unauthorized
      }
      Self::IssuerOnly
      | Self::SessionOnly
      | Self::GrantRefused(_)
      | Self::CapabilityRefused(_)
      | Self::Withheld(_)
      | Self::KeyNotHeld(_)
      | Self::PersonNotHeld(_)
      | Self::SlotsAlone => ErrorCode::Forbidden,
      Self::Unfilled(_) => ErrorCode::Unfilled,
      Self::UnknownNamespace(_)
      | Self::UnknownEntry(_)
      | Self::UnknownCall(_)
      | Self::UnknownSession
      | Self::UnknownScreen(_) => ErrorCode::NotFound,
      Self::RunnerUnreached(_) => ErrorCode::RunnerUnreached,
      Self::MalformedRecord(_) | Self::MalformedRequest(_) => ErrorCode::BadRequest,
      Self::ArgumentsMisfit(_) => ErrorCode::ArgumentsMisfit,
      Self::ToolFailed(_) => ErrorCode::ToolFailed,
      Self::Unwritable(_) | Self::Unremoved(_) | Self::HostUnreached(_) => ErrorCode::Failed,
      Self::UnknownRoute(_) | Self::MethodNotAllowed => ErrorCode::NoRoute,
      Self::Gone { .. } => ErrorCode::Gone,
    }
  }
}

// Every sentence is said, on either face: the tools face's are fixed, and the control socket's reach a token holder
// alone.
impl IntoResponse for HostError {
  fn into_response(self) -> Response {
    let code = self.code();
    let of_key = matches!(self, Self::KeyNotHeld(_) | Self::SlotsAlone);
    let mut answer = (code.status(), Json(WireError::new(code, self.to_string()))).into_response();

    if of_key {
      answer.extensions_mut().insert(KeyRefused);
    }

    answer
  }
}
