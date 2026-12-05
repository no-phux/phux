//! A divider's ratio as this window shows it ahead of the server: the
//! pointer's while a drag holds it, then what was written until the
//! replica's arrangement has it. So an arrow step moves the panes at once,
//! on the stage's spring, and a released drag stays where it was dropped
//! rather than snapping back to the old ratio and forward again on the
//! server's echo. A written ratio belongs to the session, tab and
//! connection it was written on, and waits only so long for its echo.

use std::time::{Duration, Instant};

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::Client;
use phux_protocol::ids::{OperationId, Revision, SessionKey};

use super::{MIN_RATIO, SplitPath, with_ratio};
use crate::desk::Desk;

/// The ratios ahead of the server.
#[derive(Debug, Default)]
pub(crate) struct Divider {
    /// A drag in progress: follows the pointer, written on release.
    pub(crate) held: Option<(SplitPath, f32)>,
    /// A ratio written and not yet in the replica.
    sent: Option<Sent>,
}

/// How long a written ratio shows without the replica having it. A write
/// whose answer or echo never comes gives way to the replica's ratio.
const PATIENCE: Duration = Duration::from_secs(3);

/// The session and tab (group id) a layout shows.
pub(super) type Context = (SessionKey, [u8; 16]);

#[derive(Debug)]
struct Sent {
    path: SplitPath,
    ratio: f32,
    /// The write, until the server answers it.
    operation: Option<OperationId>,
    /// The replica's revision it was written against.
    base: Option<Revision>,
    /// The session and tab it was written to: another tab with a split at
    /// the same path shows its own ratio.
    context: Context,
    /// The connection it was written on.
    epoch: u64,
    since: Instant,
}

impl Divider {
    /// A divider is being dragged.
    pub(crate) const fn dragging(&self) -> bool {
        self.held.is_some()
    }

    /// A written ratio still shows ahead of the replica.
    pub(crate) const fn ahead(&self) -> bool {
        self.sent.is_some()
    }

    /// Forget a written ratio: its write was cancelled with the placements
    /// of a server that may not be this one.
    pub(crate) fn forget(&mut self) {
        self.sent = None;
    }

    /// Age the written ratio by `by`, as if it had been waiting that long.
    #[cfg(test)]
    pub(crate) fn age(&mut self, by: Duration) {
        if let Some(sent) = self.sent.as_mut() {
            sent.since = sent.since.checked_sub(by).unwrap_or(sent.since);
        }
    }
}

impl Desk {
    /// A divider drag that ended without a drop (Escape, focus lost, a
    /// system touch cancel): the preview goes back and nothing is written.
    pub fn cancel_divider(&mut self) {
        if self.connection.divider.held.take().is_some()
            && let Some(client) = self.connection.client.clone()
        {
            self.refresh_layout(&client);
        }
    }

    /// A divider drag: preview the ratio locally, and write it on release.
    /// An arrow step is a release at once.
    pub fn drag_divider(&mut self, path: SplitPath, ratio: f32, done: bool) {
        let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        if !done {
            self.connection.divider.held = Some((path, ratio));
            self.refresh_layout(&client);
            return;
        }
        self.connection.divider.held = None;
        let base = self.revision(&client);
        if let Some((session, mut doc)) = self.arrangement(&client)
            && let Some(context) = doc.groups.get(doc.active).map(|g| (session, g.id))
            && let Some(group) = doc.active_group_mut()
            && let Some(tree) = group
                .tree
                .as_ref()
                .and_then(|t| with_ratio(t, &path, ratio))
        {
            group.tree = Some(tree);
            match self.submit_arrangement(&client, session, &doc) {
                Ok(operation) => {
                    self.connection.divider.sent = Some(Sent {
                        path,
                        ratio,
                        operation: Some(operation),
                        base,
                        context,
                        epoch: client.connection_epoch(),
                        since: Instant::now(),
                    });
                }
                Err(error) => self.divider_not_saved(&error),
            }
        }
        self.refresh_layout(&client);
        self.fit();
    }

    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    fn divider_not_saved(&mut self, error: &str) {
        eprintln!("Divider not saved: {error}");
        self.say(
            super::super::NoticeKind::Error,
            "Divider not saved. Try again.",
        );
    }

    /// `tree`, the layout of `context`, as this window shows it: the held
    /// ratio, or the one written there until the replica has it (or has
    /// moved past the arrangement it was written against, once the server
    /// answered), the connection it went on is gone, or it waited too long.
    pub(in crate::desk) fn divider_shown(
        &mut self,
        client: &Client,
        tree: LayoutNode,
        context: Option<Context>,
    ) -> LayoutNode {
        let divider = &self.connection.divider;
        if let Some((path, ratio)) = &divider.held {
            return with_ratio(&tree, path, *ratio).unwrap_or(tree);
        }
        let Some(sent) = &divider.sent else {
            return tree;
        };
        if sent.epoch != client.connection_epoch() || sent.since.elapsed() >= PATIENCE {
            self.connection.divider.sent = None;
            return tree;
        }
        // Another session or tab: its own ratio, the write kept for its own.
        if context != Some(sent.context) {
            return tree;
        }
        let held = ratio_at(&tree, &sent.path).is_some_and(|r| (r - sent.ratio).abs() < 1e-3);
        let moved_on = sent.operation.is_none() && self.revision(client) != sent.base;
        let shown = (!held && !moved_on)
            .then(|| with_ratio(&tree, &sent.path, sent.ratio))
            .flatten();
        if shown.is_none() {
            self.connection.divider.sent = None;
        }
        shown.unwrap_or(tree)
    }

    /// The server answered a layout write: a refused or lost divider write
    /// shows the replica's ratio again; an accepted one waits for it.
    pub(in crate::desk) fn divider_answered(&mut self, operation: OperationId, refused: bool) {
        let divider = &mut self.connection.divider;
        let Some(sent) = divider
            .sent
            .as_mut()
            .filter(|sent| sent.operation == Some(operation))
        else {
            return;
        };
        if !refused {
            sent.operation = None;
            return;
        }
        divider.sent = None;
        if let Some(client) = self.connection.client.clone() {
            self.refresh_layout(&client);
        }
    }

    /// The revision of the selected session's arrangement in the replica.
    fn revision(&self, client: &Client) -> Option<Revision> {
        let session = self.placement_session(client)?;
        client.with_control(|control| {
            let document = control.organization().arrangement_document(&session);
            document.map(|(_, revision, _, _)| revision)
        })
    }
}

/// The ratio of the split at `path`, if there is one.
fn ratio_at(tree: &LayoutNode, path: &[bool]) -> Option<f32> {
    let LayoutNode::Split {
        ratio, left, right, ..
    } = tree
    else {
        return None;
    };
    match path.split_first() {
        None => Some(*ratio),
        Some((false, rest)) => ratio_at(left, rest),
        Some((true, rest)) => ratio_at(right, rest),
    }
}
