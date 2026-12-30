//! Why a catalogue's ask was not done, as its status and code are answered.

use http::StatusCode;

/// A refusal of the catalogue's: the status, the kebab-case code a screen reads and the sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
  pub status: StatusCode,
  pub code: &'static str,
  pub message: String,
}

impl Refused {
  pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
    Self {
      status,
      code,
      message: message.into(),
    }
  }

  pub fn not_found(what: impl Into<String>) -> Self {
    Self::new(StatusCode::NOT_FOUND, "not-found", what)
  }

  pub fn forbidden(why: impl Into<String>) -> Self {
    Self::new(StatusCode::FORBIDDEN, "forbidden", why)
  }

  pub fn bad(why: impl Into<String>) -> Self {
    Self::new(StatusCode::BAD_REQUEST, "bad-request", why)
  }

  pub fn failed(why: impl Into<String>) -> Self {
    Self::new(StatusCode::INTERNAL_SERVER_ERROR, "failed", why)
  }

  /// The account service did not answer, so nothing is guessed.
  pub fn unchecked() -> Self {
    Self::new(
      StatusCode::SERVICE_UNAVAILABLE,
      "access-unchecked",
      "The account service did not answer, so nothing is allowed",
    )
  }

  /// The host cannot serve the catalogue yet: whoever asks goes on where it was served before.
  pub fn no_receiver(why: impl Into<String>) -> Self {
    Self::new(StatusCode::SERVICE_UNAVAILABLE, "no-receiver", why)
  }
}
