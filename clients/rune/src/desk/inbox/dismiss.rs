//! Clearing the inbox without visiting each pane. A held result or bell is
//! seen, here and on its server (as `phux seen` marks it), so every client
//! and the system notification let it go. A question or a blocked agent is
//! put away until it asks something else. A held action is never cleared:
//! deciding it is how it goes.

use std::collections::HashSet;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_UNSEEN_KEY, Scope};

use super::super::Desk;
use crate::inbox::{Item, Key};

/// The items put away, by what they ask: a new question is a new key, so it
/// shows again.
#[derive(Debug, Default)]
pub struct Dismissed(HashSet<Key>);

impl Dismissed {
    pub fn contains(&self, key: &Key) -> bool {
        self.0.contains(key)
    }

    /// Forget the keys no longer listed, so one that leaves and comes back
    /// (an agent blocked again) shows again. True when one went.
    pub(super) fn keep_listed(&mut self, listed: &[Item]) -> bool {
        let before = self.0.len();
        self.0
            .retain(|key| listed.iter().any(|item| &item.key() == key));
        self.0.len() != before
    }
}

impl Desk {
    /// Whether the person cleared the item `key` names.
    pub fn item_dismissed(&self, key: &Key) -> bool {
        self.inbox.dismissed.contains(key)
    }

    /// Clear one item. False for a held action, which only a decision
    /// clears, and for one already cleared.
    pub fn dismiss_item(&mut self, key: &Key) -> bool {
        let Key::Terminal(terminal, _) = key else {
            return false;
        };
        if self.item_dismissed(key) {
            return false;
        }
        self.mark_seen(terminal);
        // What a look can't clear (a question, a blocked agent) is put away.
        if self.activities.mark(terminal).needs_you() {
            self.inbox.dismissed.0.insert(key.clone());
        }
        self.inbox.synced = None;
        true
    }

    /// Clear every item but the held actions. True when one went.
    pub fn dismiss_all(&mut self) -> bool {
        let keys: Vec<Key> = self.inbox_items().iter().map(Item::key).collect();
        let mut cleared = false;
        for key in &keys {
            cleared |= self.dismiss_item(key);
        }
        cleared
    }

    /// Whether any listed item can be cleared.
    pub fn can_dismiss_any(&self) -> bool {
        (self.inbox_items().iter()).any(|item| matches!(item, Item::Terminal(_)))
    }

    /// `terminal` is seen here and, when its server is this one, there too:
    /// deleting the server's unseen mark sets it to `seen` for every client.
    fn mark_seen(&mut self, terminal: &ResourceId) {
        self.activities.seen(terminal);
        if !terminal.is_local() {
            return;
        }
        let Some(client) = &self.connection.client else {
            return;
        };
        client.with_control(|control| {
            let request_id = control.next_request_id();
            control.queue_frame(&FrameKind::DeleteMetadata {
                request_id,
                scope: Scope::Resource(terminal.clone()),
                key: RESOURCE_UNSEEN_KEY.to_owned(),
            });
        });
    }
}
