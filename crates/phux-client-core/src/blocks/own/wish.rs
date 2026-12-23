//! What waits for the server: where the keyboard goes next, and dividers.

use phux_core::block::{BlockKey, LayoutNode, Share};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Moved {
    pub(super) a: BlockKey,
    pub(super) b: BlockKey,
    /// Everything on the side of each, to know it by when one leaves.
    sides: Option<Sides>,
    pub(super) share: Share,
    /// The request that moves it for everyone, until it is answered.
    asked: Option<OperationId>,
    /// The session's view that has it moved.
    by: Option<u64>,
}

/// The blocks on the side of the first, and on that of the other.
type Sides = (Vec<BlockKey>, Vec<BlockKey>);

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
            moved.asked = None;
        }
        self.settle(view);
    }

    /// No divider's request is answered any more.
    pub(super) fn forget_asked(&mut self) {
        for moved in &mut self.dividers {
            moved.asked = None;
        }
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
    /// says the same or nothing is left on one side of it.
    pub fn set_divider(&mut self, view: &SessionView, a: BlockKey, b: BlockKey, share: Share) {
        self.forget_divider(a, b);
        self.dividers.push(Moved {
            a,
            b,
            sides: found(view, a, b).map(|(_, sides)| sides),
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
        self.dividers.retain_mut(|moved| {
            let over = moved.by.is_some_and(|by| view.view() >= by);
            let found = moved.find(view).filter(|_| !over);
            // Until the view has it, the layout may say the same on the way
            // there, after an earlier move of this client.
            let waits = moved.asked.is_some() || moved.by.is_some();
            found.is_some_and(|stands| stands != moved.share || waits)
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
    /// Where the layout has it. When one of the two left, others of the same
    /// sides stand for it from then on.
    fn find(&mut self, view: &SessionView) -> Option<Share> {
        let still = found(view, self.a, self.b).map(|found| (self.a, self.b, found));
        let (a, b, (stands, sides)) = still.or_else(|| {
            let (first, second) = self.sides.as_ref()?;
            let mut pairs = first
                .iter()
                .flat_map(|a| second.iter().map(move |b| (*a, *b)));
            pairs.find_map(|(a, b)| Some((a, b, found(view, a, b)?)))
        })?;
        (self.a, self.b, self.sides) = (a, b, Some(sides));
        Some(stands)
    }

    fn is_between(&self, a: BlockKey, b: BlockKey) -> bool {
        (self.a, self.b) == (a, b) || (self.a, self.b) == (b, a)
    }
}

/// The one divider between two blocks: where it stands, and what is on the
/// side of each.
fn found(view: &SessionView, a: BlockKey, b: BlockKey) -> Option<(Share, Sides)> {
    let mut node = &view.tab(view.tab_of(a)?)?.layout;
    while let LayoutNode::Split(split) = node {
        let on_first = |block| split.first.holds(block);
        node = match (on_first(a), on_first(b)) {
            (true, true) => &split.first,
            (false, false) => &split.second,
            (a_first, _) => {
                let first: Vec<_> = split.first.blocks().collect();
                let second: Vec<_> = split.second.blocks().collect();
                let sides = if a_first {
                    (first, second)
                } else {
                    (second, first)
                };
                let both = sides.0.contains(&a) && sides.1.contains(&b);
                return both.then_some((split.share, sides));
            }
        };
    }
    None
}
