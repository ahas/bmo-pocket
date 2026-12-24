//! The host's stop (docs/mcp-host.md, 「The host's stop」): whether it has been asked for, and what the host still
//! holds that it waits on, one call of which may be let go.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use axum::serve::Listener;
use tokio::sync::{oneshot, watch};

use crate::records::now_ms;

/// One thing the stop waits on, let go as it is dropped.
pub struct Held(watch::Sender<usize>);

impl Drop for Held {
  fn drop(&mut self) {
    self.0.send_modify(|count| *count -= 1);
  }
}

/// How many hold something now; a clone counts the same holds.
#[derive(Clone, Default)]
pub(crate) struct Count(watch::Sender<usize>);

impl Count {
  pub(crate) fn hold(&self) -> Held {
    self.0.send_modify(|count| *count += 1);
    Held(self.0.clone())
  }

  pub(crate) async fn emptied(&self) {
    // The sender stands in `self`, so the wait ends only at the count it asks for.
    let _ = self.0.subscribe().wait_for(|count| *count == 0).await;
  }
}

/// One call in hand as the host names it: what it asks, whose record it runs under, and when it started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InHand {
  /// `<host instance>-<number>`: the name the call is cancelled by.
  pub id: String,
  /// The entry's full name, or the tool's own name for a resource listing or read.
  pub entry: String,
  /// The holder of the record the call runs under.
  pub holder: String,
  /// When it started, in epoch milliseconds.
  pub started_at: u64,
}

// The calls in hand by the order they were taken in, each under a number of its own.
type Book = Arc<Mutex<(u64, BTreeMap<u64, Named>)>>;

// A call as the book keeps it: its name, and what tells it why it is let go.
struct Named {
  call: InHand,
  canceller: oneshot::Sender<String>,
}

/// The sentence a call the issuer let go is said with, the reason after it where one was given.
pub(crate) fn cancelled_by_issuer(what: &str, reason: Option<&str>) -> String {
  match reason.map(str::trim).filter(|reason| !reason.is_empty()) {
    Some(reason) => format!("{what} was cancelled by the issuer: {reason}"),
    None => format!("{what} was cancelled by the issuer"),
  }
}

/// One call in hand, counted and named until it is dropped.
pub struct Call {
  _held: Held,
  number: u64,
  book: Book,
  cancelled: oneshot::Receiver<String>,
}

impl Call {
  /// Ends once the call is cancelled, with the sentence saying so.
  pub async fn cancelled(&mut self) -> String {
    (&mut self.cancelled)
      .await
      .expect("the book keeps a call's canceller until it is used or the call is over")
  }
}

impl Drop for Call {
  fn drop(&mut self) {
    self.book.lock().unwrap_or_else(PoisonError::into_inner).1.remove(&self.number);
  }
}

/// A listener counted as listening until it is dropped.
pub struct Listening<L> {
  // Before the hold, so the socket is closed by the time the count says so.
  listener: L,
  _held: Held,
}

impl<L: Listener> Listener for Listening<L> {
  type Io = L::Io;
  type Addr = L::Addr;

  async fn accept(&mut self) -> (Self::Io, Self::Addr) {
    self.listener.accept().await
  }

  fn local_addr(&self) -> io::Result<Self::Addr> {
    self.listener.local_addr()
  }
}

/// Whether the host was asked to stop, the calls it is asking now, and the work beyond those it finishes first.
pub struct Drain {
  // A random name of this host's run, so no call of another run answers to an id of this one.
  instance: String,
  stopping: watch::Sender<bool>,
  calls: Count,
  book: Book,
  finishing: Count,
  listening: Count,
  resumable: Count,
}

impl Default for Drain {
  fn default() -> Self {
    Self {
      instance: format!("{:08x}", rand::random::<u32>()),
      stopping: watch::Sender::default(),
      calls: Count::default(),
      book: Book::default(),
      finishing: Count::default(),
      listening: Count::default(),
      resumable: Count::default(),
    }
  }
}

impl Drain {
  /// The name of this host's run, which its calls' ids and its own socket carry.
  pub fn instance(&self) -> &str {
    &self.instance
  }

  /// A listener of the host's, counted while it listens.
  pub fn counted<L>(&self, listener: L) -> Listening<L> {
    Listening {
      listener,
      _held: self.listening.hold(),
    }
  }

  /// Ends once every counted listener is closed.
  pub async fn closed(&self) {
    self.listening.emptied().await;
  }

  /// A call the next host takes up again, held until its run here has ended or been let go.
  pub fn resumable(&self) -> Held {
    self.resumable.hold()
  }

  /// Ends once no call the next host takes up again is still this one's to run.
  pub async fn handed_over(&self) {
    self.resumable.emptied().await;
  }

  /// The stop asked for: from here no new call is taken.
  pub fn stop(&self) {
    self.stopping.send_replace(true);
  }

  /// Whether the stop has been asked for.
  pub fn is_stopping(&self) -> bool {
    *self.stopping.borrow()
  }

  /// Ends once the stop has been asked for, at once where it already has.
  pub async fn stopping(&self) {
    let _ = self.stopping.subscribe().wait_for(|stopping| *stopping).await;
  }

  /// One call of a tool in hand from now, which `in_hand` names.
  pub fn call(&self, entry: String, holder: String) -> Call {
    let (canceller, cancelled) = oneshot::channel();
    let number = {
      let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);

      book.0 += 1;

      let number = book.0;
      let call = InHand {
        id: format!("{}-{number}", self.instance),
        entry,
        holder,
        started_at: now_ms(),
      };

      book.1.insert(number, Named { call, canceller });
      number
    };

    Call {
      _held: self.calls.hold(),
      number,
      book: self.book.clone(),
      cancelled,
    }
  }

  /// The call in hand of this id let go, its asking told why, and no longer named; none where no call of that id
  /// is in hand.
  pub fn cancel(&self, id: &str, reason: Option<&str>) -> Option<InHand> {
    let mut book = self.book.lock().unwrap_or_else(PoisonError::into_inner);
    let number = book.1.iter().find(|(_, named)| named.call.id == id).map(|(number, _)| *number)?;
    let named = book.1.remove(&number)?;

    named.canceller.send(cancelled_by_issuer(&named.call.entry, reason)).ok()?;
    Some(named.call)
  }

  /// Work the host keeps on with around a call — an asynchronous call's record, a scheduled call's ending — which
  /// the stop waits on and `in_hand` does not name.
  pub fn finishing(&self) -> Held {
    self.finishing.hold()
  }

  /// Each call of a tool in hand now, in the order they were taken in.
  pub fn in_hand(&self) -> Vec<InHand> {
    self
      .book
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .1
      .values()
      .map(|named| named.call.clone())
      .collect()
  }

  /// Ends once nothing is held. Work kept on with holds the calls it makes, so it is waited on first.
  pub async fn emptied(&self) {
    self.finishing.emptied().await;
    self.calls.emptied().await;
  }
}
