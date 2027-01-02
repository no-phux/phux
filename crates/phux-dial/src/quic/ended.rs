//! Why a QUIC connection ended, as it was said first.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::{QuicDial, close_error, dial_stream};
use crate::DialError;

/// How long the second dial of [`Ended::asks_again`] may take.
const ASKS_WITHIN: Duration = Duration::from_secs(3);

/// Keeps the first reason why a connection ended.
///
/// A server forgets a connection soon after it closed it. To a client that was slow and answers only
/// then it says "reset", and with that quinn replaces the reason that it had: who was refused would
/// hear of a lost connection. Of both in one go quinn tells only the reset: [`Self::asks_again`] is for that.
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

    /// Whether the server refuses who was only told "reset", by one more dial of `plan`.
    ///
    /// For a connection on which the server said nothing yet. `None` if it was no reset, or if the second
    /// dial is not refused: then the first was lost in some other way.
    pub async fn asks_again(&self, plan: &QuicDial) -> Option<DialError> {
        self.why()?;
        if self.first.get() != Some(&quinn::ConnectionError::Reset) {
            return None;
        }
        // Boxed: a dial is long.
        let asked = Box::pin(async {
            let (_endpoint, connection, _stream) = match dial_stream(plan).await {
                Ok(dialed) => dialed,
                Err(why) => return why,
            };
            close_error(&connection.closed().await)
        });
        let why = tokio::time::timeout(ASKS_WITHIN, asked).await.ok()?;
        matches!(why, DialError::AuthRefused(_)).then_some(why)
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
