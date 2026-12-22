//! What waits for the server: where the keyboard goes next, and dividers.

use phux_core::block::{BlockKey, LayoutNode, Share, Stack};

use super::{OperationId, Outcome, Own, SessionView};

/// What to do once a request was answered ([`Own::asked`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Give the keyboard to the block it makes, or to the one in front of the
    /// first spot of the tab it makes, unless the person goes somewhere else
    /// first.
    Focus,
    /// It moves the divider between these two for everyone. Draw it where it
    /// was dragged until that is so, and back where it stood if refused.
    Divider(BlockKey, BlockKey),
}

/// Where the keyboard is to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wish {
    /// To what this request makes.
    Asked(OperationId),
    /// To this block, once it is here.
    Block {
        block: BlockKey,
        /// The session's view that must have it, if it has it at all.
        by: Option<u64>,
        /// It is the first of a new tab. What is in front there gets it.
        in_new_tab: bool,
    },
}

/// A divider that stands elsewhere than the layout says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moved {
    pub(super) a: BlockKey,
    pub(super) b: BlockKey,
    pub(super) share: Share,
    /// The request that moves it for everyone.
    asked: Option<OperationId>,
    /// The session's view that has it moved.
    by: Option<u64>,
}

impl Own {
    /// A request was sent, and this is to follow when it was done. Nothing
    /// else has to be remembered about it.
    pub fn asked(&mut self, operation: OperationId, then: Then) {
        match then {
            Then::Focus => self.wish = Some(Wish::Asked(operation)),
            Then::Divider(a, b) => {
                let mut moved = self.dividers.iter_mut();
                if let Some(moved) = moved.find(|moved| moved.is_between(a, b)) {
                    moved.asked = Some(operation);
                }
            }
        }
    }

    /// A request was answered. Give it every outcome; those it knows nothing
    /// of change nothing.
    pub fn answered(&mut self, view: &SessionView, outcome: &Outcome) {
        let done = outcome.result.as_ref().ok();
        let session = view.session().key;
        let by = done.and_then(|done| {
            let mut views = done.views.iter();
            views
                .find(|(key, _)| *key == session)
                .map(|(_, view)| *view)
        });
        if self.wish == Some(Wish::Asked(outcome.operation)) {
            let made = done.and_then(|done| done.blocks.first());
            self.wish = made.map(|made| Wish::Block {
                block: made.block,
                by,
                in_new_tab: done.is_some_and(|done| !done.tabs.is_empty()),
            });
        }
        let asked = |moved: &Moved| moved.asked == Some(outcome.operation);
        if done.is_none() {
            self.dividers.retain(|moved| !asked(moved));
        }
        for moved in self.dividers.iter_mut().filter(|moved| asked(moved)) {
            moved.by = by;
        }
        self.settle(view);
    }

    /// Give the keyboard to a block as soon as it is here, unless the person
    /// goes somewhere else first.
    pub fn focus_when_here(&mut self, view: &SessionView, block: BlockKey) {
        if !self.focus(view, block) {
            self.wish = Some(Wish::Block {
                block,
                by: None,
                in_new_tab: false,
            });
        }
    }

    /// Draw the divider between two blocks at `share` here only: while it is
    /// dragged, or always when the server shares no dividers
    /// ([`crate::blocks::Rules::shared_dividers`]).
    ///
    /// When a drag ends, send [`crate::blocks::Request::divider`] and call
    /// [`Self::asked`] with [`Then::Divider`]. It also ends when the layout
    /// says the same or the two are no longer beside each other.
    pub fn set_divider(&mut self, a: BlockKey, b: BlockKey, share: Share) {
        self.forget_divider(a, b);
        self.dividers.push(Moved {
            a,
            b,
            share,
            asked: None,
            by: None,
        });
    }

    /// Draw it where the layout says.
    pub fn forget_divider(&mut self, a: BlockKey, b: BlockKey) {
        self.dividers.retain(|moved| !moved.is_between(a, b));
    }

    pub(super) fn settle_dividers(&mut self, view: &SessionView) {
        self.dividers.retain(|moved| {
            let tab = view.tab_of(moved.a).and_then(|tab| view.tab(tab));
            let stands = tab.and_then(|tab| divider(&tab.layout, moved.a, moved.b));
            let over = moved.by.is_some_and(|by| view.view() >= by);
            !over && stands.is_some_and(|stands| stands != moved.share)
        });
    }

    pub(super) fn settle_wish(&mut self, view: &SessionView) {
        let Some(Wish::Block {
            block,
            by,
            in_new_tab,
        }) = self.wish
        else {
            return;
        };
        let front = || {
            let tab = view.tab(view.tab_of(block)?)?;
            Some(tab.layout.stack_of(block)?.default_front())
        };
        let block = in_new_tab.then(front).flatten().unwrap_or(block);
        // Once the view has all of the change, the block is here or it never
        // will be: it went to another session, or is gone again.
        if self.go(view, block) || by.is_some_and(|by| view.view() >= by) {
            self.wish = None;
        }
    }
}

impl Moved {
    fn is_between(&self, a: BlockKey, b: BlockKey) -> bool {
        (self.a, self.b) == (a, b) || (self.a, self.b) == (b, a)
    }
}

/// Where the one divider between two blocks stands.
fn divider(layout: &LayoutNode<Stack>, a: BlockKey, b: BlockKey) -> Option<Share> {
    let LayoutNode::Split(split) = layout else {
        return None;
    };
    match (split.first.holds(a), split.first.holds(b)) {
        (true, true) => divider(&split.first, a, b),
        (false, false) => divider(&split.second, a, b),
        _ => (split.second.holds(a) || split.second.holds(b)).then_some(split.share),
    }
}
