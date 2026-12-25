//! What a tool answers with: the protocol's tool result, and lines held under the answer's ceiling.

use bmo_text::answer_cap::{Said, cap_items};

pub use bmo_app_call::{Answer, CallError, Content};

/// Lines, under the ceiling every verb answers under, with what was cut said in the answer itself:
/// a tool result is one text, and a caller told nothing would read a short answer as the whole.
pub fn answer_lines(lines: &[String], how: &str) -> Answer {
  let capped = cap_items(lines, |kept| kept.join("\n"), &Said::new("lines", how));
  let mut said = capped.kept;

  said.extend(capped.note);
  Answer::text(said.join("\n"))
}
