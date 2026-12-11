//! The relations the host owes the account service: the rows a tool's service and a person's own tools stand on
//! (docs/mcp-host.md, 「The account service judges」). A row is owed from the moment the catalogue names it until it
//! is written or the account service refuses it for good, and the host writes what is owed in a task of its own, so
//! no row waits for a restart.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

/// One relation as it is written: its subject, relation and object.
pub type Row = (String, String, String);

/// How long the task waits before it writes again: `first` while nothing fails, doubling at each failure up to
/// `longest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
  pub first: Duration,
  pub longest: Duration,
}

impl Default for Pace {
  fn default() -> Self {
    Self {
      first: Duration::from_secs(5),
      longest: Duration::from_secs(60),
    }
  }
}

impl Pace {
  /// The pause after a pass that left a row owed, `last` being the pause before it.
  pub fn after_failure(&self, last: Duration) -> Duration {
    last.saturating_mul(2).clamp(self.first, self.longest.max(self.first))
  }
}

/// How an owed row ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
  /// The account service took it.
  Written,
  /// The account service refused it for good, so it is not asked again.
  Dropped,
}

#[derive(Default)]
struct State {
  owed: BTreeSet<Row>,
  written: BTreeSet<Row>,
  dropped: BTreeSet<Row>,
  /// The owed rows whose failure was said already, so a row failing at each pass is said once.
  said: BTreeSet<Row>,
}

/// The rows owed, written and dropped in this run.
#[derive(Default)]
pub struct Rows {
  state: Mutex<State>,
}

impl Rows {
  fn locked(&self) -> std::sync::MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
  }

  /// These rows owed, but for those this run wrote or dropped already: what a row written stands as is the account
  /// service's to say, not the catalogue's.
  pub fn owe(&self, rows: impl IntoIterator<Item = Row>) {
    let mut state = self.locked();

    for row in rows {
      if !state.written.contains(&row) && !state.dropped.contains(&row) {
        state.owed.insert(row);
      }
    }
  }

  /// The rows owed now.
  pub fn owed(&self) -> Vec<Row> {
    self.locked().owed.iter().cloned().collect()
  }

  /// Whether the row is owed now.
  pub fn is_owed(&self, row: &Row) -> bool {
    self.locked().owed.contains(row)
  }

  /// Whether this run wrote the row.
  pub fn is_written(&self, row: &Row) -> bool {
    self.locked().written.contains(row)
  }

  /// The row owed no longer.
  pub fn settle(&self, row: &Row, how: Settled) {
    let mut state = self.locked();

    state.owed.remove(row);
    state.said.remove(row);

    match how {
      Settled::Written => state.written.insert(row.clone()),
      Settled::Dropped => state.dropped.insert(row.clone()),
    };
  }

  /// Whether this is the first failure said of the row since it was owed.
  pub fn first_failure(&self, row: &Row) -> bool {
    self.locked().said.insert(row.clone())
  }
}
