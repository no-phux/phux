//! Two linked creators that do very little.
//!
//! [`Echo`] is typed into: it has a stream, a fast way in, a size and
//! something to carry through an upgrade. [`Board`] is not: it has a
//! snapshot, a log, methods and questions, and one block of its own that it
//! announces.

mod board;
mod echo;

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use phux_core::OperationId;
use phux_core::block::{BlockKey, Opaque, RunId};
use phux_resource::creator::{Local, StartFailed};

pub use board::Board;
pub use echo::Echo;

/// A run, as a creator keeps it.
type RunKey = (BlockKey, RunId);

/// A name this module wrote itself.
fn named<T: std::str::FromStr>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|_| unreachable!("{text} is a good name"))
}

fn opaque(format: &str, bytes: impl Into<Bytes>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

fn now<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bad_options(why: &str) -> StartFailed {
    StartFailed {
        stage: "options".to_owned(),
        errno: None,
        why: why.to_owned(),
    }
}

/// The first answer to each operation, for repeats.
#[derive(Debug)]
struct Answers<T>(BTreeMap<OperationId, T>);

impl<T> Default for Answers<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Clone> Answers<T> {
    fn first(&mut self, operation: OperationId, answer: impl FnOnce() -> T) -> T {
        if let Some(first) = self.0.get(&operation) {
            return first.clone();
        }
        let first = answer();
        self.0.insert(operation, first.clone());
        first
    }
}
