//! Tells phones that are away how much waits for the person, and how much works.
//! The server says whom, and when; nothing else leaves this computer.

use serde::Deserialize;

use super::edge::Edge;
use super::words::ToServer;
use crate::push::live::{Counts, post};
use crate::push::{GrantValue, parse_grant};

/// What a phone left: where to post, and the secret for it. It is never printed.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Left(serde_json::Value);

impl std::fmt::Debug for Left {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Left(..)")
    }
}

impl Left {
    fn read(&self) -> Result<GrantValue, String> {
        parse_grant(self.0.to_string().as_bytes())
    }
}

/// One phone, and what it is to show.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    /// What it left.
    pub to: Left,
    /// How many wait for the person.
    pub waiting: usize,
    /// How many work.
    pub working: usize,
}

impl Edge {
    /// Say whether something could be posted to what a phone wants to leave.
    pub(super) async fn says_grant(&self, ask: u64, left: &Left) {
        let why = left.read().err();
        let grant = why.is_none();
        self.say(&ToServer::Grant { ask, grant, why }).await;
    }
}

/// Post it. One that fails is not sent again: the next change says what is true
/// then.
pub(super) fn pushes(asked: &Push) {
    let to = match asked.to.read() {
        Ok(to) => to,
        Err(why) => {
            tracing::warn!(%why, "what a phone left is of no use");
            return;
        }
    };
    let counts = Counts {
        waiting: asked.waiting,
        working: asked.working,
    };
    tokio::spawn(async move {
        match post(&to, counts).await {
            Ok(200..300) => {}
            Ok(status) => tracing::warn!(status, "the gateway refused the counts"),
            Err(why) => tracing::warn!(%why, "the counts did not reach the gateway"),
        }
    });
}
