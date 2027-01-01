//! Tells phones that are away how much waits for the person, and how much works.
//! The server says whom, and when; nothing else leaves this computer.

use std::cell::RefCell;
use std::collections::BTreeMap;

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

/// What is being posted, by what the phone left: one at a time for each, or an
/// old count could come after a newer one. Behind it waits only the newest.
pub(super) type Posts = RefCell<BTreeMap<String, Option<Counts>>>;

impl Edge {
    pub(super) fn pushes(&self, asked: &Push) {
        let to = match asked.to.read() {
            Ok(to) => to,
            Err(why) => {
                tracing::warn!(%why, "what a phone left is of no use");
                return;
            }
        };
        let mut counts = Counts {
            waiting: asked.waiting,
            working: asked.working,
        };
        let phone = asked.to.0.to_string();
        if let Some(waits) = self.0.posts.borrow_mut().get_mut(&phone) {
            *waits = Some(counts);
            return;
        }
        self.0.posts.borrow_mut().insert(phone.clone(), None);
        let edge = self.clone();
        tokio::task::spawn_local(async move {
            loop {
                tell(&to, counts).await;
                let mut posts = edge.0.posts.borrow_mut();
                let Some(next) = posts.get_mut(&phone).and_then(Option::take) else {
                    posts.remove(&phone);
                    return;
                };
                counts = next;
            }
        });
    }
}

/// Post it. One that fails is not sent again: the next change says what is true
/// then.
async fn tell(to: &GrantValue, counts: Counts) {
    match post(to, counts).await {
        Ok(200..300) => {}
        Ok(status) => tracing::warn!(status, "the gateway refused the counts"),
        Err(why) => tracing::warn!(%why, "the counts did not reach the gateway"),
    }
}
