//! Window-owned divider presentation: durable local ratios and a transient
//! pointer gesture share one owner. Neither publishes an arrangement write.

use phux_client_core::layout::{ArrangementDoc, ClientGeometry, LayoutNode};
use phux_client_runtime::Client;
use phux_protocol::ids::{OperationId, SessionKey};

use super::{MIN_RATIO, SplitPath, geometry::Geometry, with_ratio};
use crate::desk::Desk;

#[derive(Debug, Default)]
pub(crate) struct Divider {
    /// Committed ratios and their identity witness outlive a cancelled drag.
    pub(super) geometry: Geometry,
    pub(crate) held: Option<(SplitPath, f32)>,
    context: Option<Context>,
    topology: Option<LayoutNode>,
}

pub(super) type Context = (SessionKey, [u8; 16]);

impl Divider {
    pub(crate) const fn dragging(&self) -> bool {
        self.held.is_some()
    }

    /// Compatibility with the shared-placement polling seam: geometry never
    /// waits for a server receipt.
    #[expect(
        clippy::unused_self,
        reason = "shared placement callers retain their polling interface; local geometry never waits"
    )]
    pub(crate) const fn ahead(&self) -> bool {
        false
    }

    pub(crate) fn forget(&mut self) {
        self.held = None;
        self.context = None;
        self.topology = None;
    }

    /// A gesture cannot continue against a replacement group/tree, even if
    /// its path still addresses a split. Slot selection is not topology.
    pub(super) fn reconcile(&mut self, session: SessionKey, doc: &ArrangementDoc) {
        let Some((old_session, group)) = self.context else {
            return;
        };
        if old_session != session || doc.groups.get(doc.active).map(|g| g.id) != Some(group) {
            self.forget();
            return;
        }
        if let Some(tree) = &self.topology
            && ClientGeometry::default().record(doc, group, tree).is_err()
        {
            self.forget();
        }
    }
}

impl Desk {
    /// Escape, focus loss or touch cancellation discards only the preview.
    pub fn cancel_divider(&mut self) {
        let held = self.connection.divider.dragging();
        self.connection.divider.forget();
        if held && let Some(client) = self.connection.client.clone() {
            self.refresh_layout(&client);
        }
    }

    /// Preview locally while held, commit locally on release/arrow step.
    pub fn drag_divider(&mut self, path: SplitPath, ratio: f32, done: bool) {
        if !ratio.is_finite() {
            return;
        }
        let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some((session, doc)) = self.divider_arrangement(&client) else {
            return;
        };
        let Some(group) = doc.groups.get(doc.active) else {
            return;
        };
        let Some(tree) = group.state.tree.as_ref() else {
            return;
        };
        if !done {
            let divider = &mut self.connection.divider;
            divider.held = Some((path, ratio));
            divider.context = Some((session, group.id));
            divider.topology = Some(tree.clone());
            self.refresh_layout(&client);
            return;
        }
        self.connection.divider.forget();
        if let Some(tree) = with_ratio(tree, &path, ratio) {
            match self.record_client_geometry(&client, group.id, &tree) {
                Ok(_) => return,
                Err(error) => self.divider_not_saved(&error),
            }
        }
        // A refused or vanished target must not leave the old held preview
        // painted until some later poll happens to refresh the window.
        self.refresh_layout(&client);
        self.fit();
    }

    fn divider_arrangement(&mut self, client: &Client) -> Option<(SessionKey, ArrangementDoc)> {
        let was_dragging = self.connection.divider.dragging();
        let arrangement = self.effective_arrangement(client);
        let retired = was_dragging && !self.connection.divider.dragging();
        if retired || !self.connection.divider.geometry.owned() {
            self.connection.divider.forget();
            self.refresh_layout(client);
            self.fit();
            return None;
        }
        arrangement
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

    /// Painting uses the private projection, with a context-qualified gesture
    /// preview on top. The divider owner retains committed geometry.
    pub(in crate::desk) fn divider_shown(
        &self,
        _client: &Client,
        tree: LayoutNode,
        context: Option<Context>,
    ) -> LayoutNode {
        let divider = &self.connection.divider;
        if divider.context == context
            && let Some((path, ratio)) = &divider.held
        {
            return with_ratio(&tree, path, *ratio).unwrap_or(tree);
        }
        tree
    }

    /// Shared topology operation outcomes cannot change local geometry.
    #[expect(
        clippy::unused_self,
        reason = "shared placement outcomes retain their callback interface, but cannot affect private geometry"
    )]
    pub(in crate::desk) const fn divider_answered(&self, _operation: OperationId, _refused: bool) {}
}
