//! Why a QUIC connection ended, as it was said first.

use std::sync::{Arc, OnceLock};

use super::close_error;
use crate::DialError;

/// Keeps the first reason why a connection ended.
///
/// A server forgets a connection soon after it closed it. To a client that was slow and answers only
/// then it says "reset", and with that quinn replaces the reason that it had: who was refused would
/// hear of a lost connection. Of both in one go quinn tells only the reset, and so does this.
#[derive(Debug)]
pub struct Ended {
    first: Arc<OnceLock<quinn::ConnectionError>>,
    connection: quinn::Connection,
    listens: tokio::task::AbortHandle,
}

impl Ended {
    /// Listens from now on, so this belongs right behind the dial, in a tokio runtime.
    #[must_use]
    pub fn of(connection: &quinn::Connection) -> Self {
        let first = Arc::new(OnceLock::new());
        let (keeps, heard) = (Arc::clone(&first), connection.clone());
        let listens = tokio::spawn(async move {
            let why = heard.closed().await;
            keeps.get_or_init(|| why);
        });
        Self {
            first,
            connection: connection.clone(),
            listens: listens.abort_handle(),
        }
    }

    /// Why it ended, once it has.
    #[must_use]
    pub fn why(&self) -> Option<DialError> {
        if let Some(why) = self.first.get() {
            return Some(close_error(why));
        }
        let why = self.connection.close_reason()?;
        Some(close_error(self.first.get_or_init(|| why)))
    }
}

/// What listens has the connection too, which would stay open for that.
impl Drop for Ended {
    fn drop(&mut self) {
        self.listens.abort();
    }
}

#[cfg(test)]
mod tests;
