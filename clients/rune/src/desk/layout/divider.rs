//! Window-owned divider presentation: durable local ratios and a transient
//! pointer gesture share one owner. Neither publishes an arrangement write.

use std::sync::atomic::{AtomicU32, Ordering};

use phux_client_core::layout::{ArrangementDoc, ClientGeometry, LayoutNode, TopologySnapshot};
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
    pointer: Option<PointerCapture>,
}

#[derive(Debug)]
struct PointerCapture {
    token: u32,
    path: SplitPath,
    ratio: f32,
}

// Rune retains one f32 scratch value for a pointer capture. Its bits carry
// this opaque token, never an arithmetic float. Process-unique, non-wrapping
// tokens prevent an old native callback addressing a replacement Connection.
static NEXT_POINTER: AtomicU32 = AtomicU32::new(1);

fn pointer_token() -> Option<u32> {
    NEXT_POINTER
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
            next.checked_add(1)
        })
        .ok()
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
        self.pointer = None;
    }

    /// Per-fold evidence catches A->B->A even when no view saw B. Compare
    /// only the captured group: another group's edits cannot retire this drag.
    pub(super) fn reconcile_observed(
        &mut self,
        session: SessionKey,
        doc: &ArrangementDoc,
        observation: &TopologySnapshot,
    ) {
        if let Some((_, group)) = self.context {
            let previous = self.geometry.group_token(group);
            if previous.is_none() || previous != observation.group_token(group) {
                self.forget();
            }
        }
        self.geometry.observe(doc, observation);
        self.reconcile(session, doc);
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

    /// Native pointer phases carry their originating capture token. A Move
    /// or Up can never become a new gesture or a standalone keyboard step.
    pub(crate) fn pointer_divider(
        &mut self,
        path: SplitPath,
        horizontal: bool,
        drag: &mut rune::Drag,
    ) {
        if drag.phase == rune::Phase::Down {
            drag.data = self.begin_divider_pointer(path).map_or(0.0, f32::from_bits);
            return;
        }
        let Some(capture) = self
            .connection
            .divider
            .pointer
            .as_ref()
            .filter(|capture| capture.token == drag.data.to_bits() && capture.path == path)
        else {
            return;
        };
        if drag.cancelled() {
            self.cancel_divider();
            return;
        }
        let span = self.split_span(&path, horizontal).max(1.0);
        let travel = if horizontal { drag.dx } else { drag.dy };
        let ratio = capture.ratio + travel / span;
        self.drag_divider(path, ratio, drag.phase == rune::Phase::Up);
    }

    fn begin_divider_pointer(&mut self, path: SplitPath) -> Option<u32> {
        self.cancel_divider();
        let client = self.connection.client.clone()?;
        let (session, doc) = self.divider_arrangement(&client)?;
        let group = doc.groups.get(doc.active)?;
        let tree = group.state.tree.as_ref()?;
        let ratio = ratio_at(tree, &path)?;
        let token = pointer_token()?;
        let divider = &mut self.connection.divider;
        divider.held = Some((path.clone(), ratio));
        divider.context = Some((session, group.id));
        divider.topology = Some(tree.clone());
        divider.pointer = Some(PointerCapture { token, path, ratio });
        self.refresh_layout(&client);
        Some(token)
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

    /// Move the focused pane's nearest divider across (`horizontal`) or
    /// down the window by `step` of its split, as an arrow on the
    /// focused divider does. Nothing when no such divider holds the pane.
    pub(crate) fn nudge_divider(&mut self, horizontal: bool, step: f32) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(focused) = self.shown_layout_owner().cloned() else {
            return;
        };
        let Some((_, doc)) = self.divider_arrangement(&client) else {
            return;
        };
        let tree = doc
            .groups
            .get(doc.active)
            .and_then(|g| g.state.tree.as_ref());
        let Some((path, ratio)) = tree.and_then(|tree| nearest_split(tree, &focused, horizontal))
        else {
            return;
        };
        self.drag_divider(path, ratio + step, true);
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

/// The deepest split over `leaf` that lies across (`horizontal`: side by
/// side) or stacks, with its path and ratio.
fn nearest_split(
    tree: &LayoutNode,
    leaf: &phux_protocol::ids::ResourceId,
    horizontal: bool,
) -> Option<(SplitPath, f32)> {
    let mut at = tree;
    let mut path = SplitPath::new();
    let mut found = None;
    while let LayoutNode::Split {
        dir,
        ratio,
        left,
        right,
    } = at
    {
        if (*dir == phux_client_core::layout::SplitDir::Horizontal) == horizontal {
            found = Some((path.clone(), *ratio));
        }
        let right_side = !super::leaves(left).contains(leaf);
        path.push(right_side);
        at = if right_side { right } else { left };
    }
    (at == &LayoutNode::Leaf(leaf.clone()))
        .then_some(found)
        .flatten()
}
