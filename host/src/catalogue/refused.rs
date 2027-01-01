//! Why a catalogue's ask was not done, as its status and code are answered.

use std::borrow::Cow;

use http::StatusCode;

/// A refusal of the catalogue's: the status, the kebab-case code a screen reads and the sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
  pub status: StatusCode,
  pub code: Cow<'static, str>,
  pub message: String,
}

impl Refused {
  pub fn new(status: StatusCode, code: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
    Self {
      status,
      code: code.into(),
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

  /// What the record or its files would not give, the sentence as it was said.
  pub fn app(why: impl Into<String>) -> Self {
    Self::new(StatusCode::UNPROCESSABLE_ENTITY, "app-refused", why)
  }

  /// Why a bundle or a listing's picture was not taken, by the code its sentence opens with.
  pub fn picture(why: String) -> Self {
    const CODES: [&str; 3] = ["picture-unreadable", "picture-too-large", "picture-too-many"];

    let said = why.split_once(": ").map(|(said, _)| said);

    if said == Some("picture-missing") {
      return Self::not_found(why);
    }

    if said == Some("name-taken") {
      return Self::new(StatusCode::CONFLICT, "name-taken", why);
    }

    match CODES.into_iter().find(|code| said == Some(*code)) {
      Some(code) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, why),
      None => Self::app(why),
    }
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
