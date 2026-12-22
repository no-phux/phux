//! [`Own`]: what one client chose for itself.

use std::collections::BTreeMap;

use phux_core::block::{BlockKey, LayoutNode, Share, Side, Stack, TabKey};

use super::screen::{Screen, Spot, nearest};
use super::view::SessionView;

/// What one client chose about one session, and nobody else sees: the tab on
/// screen, and in each tab the block with the keyboard, whether it is zoomed
/// and which block of each stack is in front.
///
/// Everything is named by key. After the session changed, [`Self::settle`]
/// follows it: the keyboard stays with its block wherever anyone moves that,
/// and goes to another only when it left the screen. Keep one per session
/// and switching between sessions keeps all of it.
///
/// None of this ever reaches the layout. Even without settling, what
/// [`Self::screen`] gives the keyboard is always something it shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Own {
    /// A detached block shown by itself, over the tabs.
    alone: Option<BlockKey>,
    tab: Option<TabKey>,
    /// Where that tab was in the order, for when it goes.
    index: usize,
    tabs: BTreeMap<TabKey, InTab>,
    /// Blocks put in front of a stack.
    fronts: BTreeMap<BlockKey, Front>,
    /// Counts choices, to tell the later of two.
    choices: u64,
    /// Dividers that stand elsewhere than the layout says.
    dividers: Vec<(BlockKey, BlockKey, Share)>,
}

/// One tab's choices.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InTab {
    focus: BlockKey,
    zoomed: bool,
    /// Blocks that had the keyboard before, the last one last.
    before: Vec<BlockKey>,
}

/// A choice of what is in front of a stack. It is about that stack: it ends
/// when the block is moved in with others.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Front {
    /// The others of the stack.
    behind: Vec<BlockKey>,
    chosen: u64,
}

/// Most blocks remembered in [`InTab::before`].
const MOST_BEFORE: usize = 32;

/// What the choices come to in the session as it is now.
struct Now {
    tab: TabKey,
    drawn: LayoutNode<Stack>,
    focus: BlockKey,
    zoomed: bool,
}

impl Own {
    /// Nothing chosen yet: the first tab and its first block.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Follow the session after it changed.
    pub fn settle(&mut self, view: &SessionView) {
        if let Some(block) = self.alone
            && self.is_alone(view).is_none()
        {
            self.alone = None;
            // Someone gave it a spot. Whoever looks at it goes along.
            if view.tab_of(block).is_some() {
                self.focus(view, block);
            }
        }
        if let Some(now) = self.now(view) {
            // Its block went to another tab, and the zoom with it. What was
            // behind that block has its spot now.
            let left = self.tab.filter(|left| *left != now.tab);
            if let Some(left) = left.and_then(|left| self.now_in(view, left)) {
                let zoomed = false;
                self.keep(view, &Now { zoomed, ..left });
            }
            self.keep(view, &now);
        } else {
            self.tab = None;
        }
        // Only now: a block may have left its tab in the change that ended it.
        self.tabs.retain(|tab, _| view.tab(*tab).is_some());
        self.settle_fronts(view);
        self.dividers.retain(|(a, b, share)| {
            let tab = view.tab_of(*a).and_then(|tab| view.tab(tab));
            let stands = tab.and_then(|tab| divider(&tab.layout, *a, *b));
            stands.is_some_and(|stands| stands != *share)
        });
    }

    /// What to draw. `None` when the session has nothing to show.
    #[must_use]
    pub fn screen(&self, view: &SessionView) -> Option<Screen> {
        if let Some(block) = self.is_alone(view) {
            return Some(Screen {
                tab: None,
                layout: LayoutNode::Leaf(Spot {
                    shown: block,
                    strip: vec![block],
                }),
                focus: block,
                zoomed: false,
            });
        }
        let mut now = self.now(view)?;
        for (a, b, share) in &self.dividers {
            // One whose blocks are not both here is about another tab.
            let _ = now.drawn.set_divider(*a, *b, *share);
        }
        let mut spots = |stack: &Stack| {
            let seen = !now.zoomed || stack.holds(now.focus);
            seen.then(|| Spot {
                shown: self.in_front(stack, Some(now.focus)),
                strip: stack.blocks().to_vec(),
            })
        };
        Some(Screen {
            tab: Some(now.tab),
            layout: now.drawn.filter_map(&mut spots)?,
            focus: now.focus,
            zoomed: now.zoomed,
        })
    }

    /// The block that gets what is typed.
    #[must_use]
    pub fn focused(&self, view: &SessionView) -> Option<BlockKey> {
        let alone = self.is_alone(view);
        alone.or_else(|| self.now(view).map(|now| now.focus))
    }

    /// The block that gets what is typed once that tab is on screen, and
    /// whether it is zoomed there.
    #[must_use]
    pub fn focus_in(&self, view: &SessionView, tab: TabKey) -> Option<(BlockKey, bool)> {
        let now = self.now_in(view, tab)?;
        Some((now.focus, now.zoomed))
    }

    /// Show a block and give it the keyboard: its tab, in front of its
    /// stack, and no longer behind another that is zoomed. One in no tab is
    /// shown by itself. False when it is not here or is closing.
    pub fn focus(&mut self, view: &SessionView, block: BlockKey) -> bool {
        if view.closing(block).is_some() {
            return false;
        }
        let Some(tab) = view.tab_of(block) else {
            let here = view.block(block).is_some();
            if here {
                self.alone = Some(block);
            }
            return here;
        };
        let Some(mut now) = self.now_in(view, tab) else {
            return false;
        };
        self.alone = None;
        now.zoomed &= now.focus == block;
        now.focus = block;
        self.keep(view, &now);
        self.choose(view, tab, block);
        true
    }

    /// Show a tab as it was left. False when it is not here or all of it is
    /// closing.
    pub fn show_tab(&mut self, view: &SessionView, tab: TabKey) -> bool {
        let Some(now) = self.now_in(view, tab) else {
            return false;
        };
        self.alone = None;
        self.keep(view, &now);
        true
    }

    /// Zoom the block with the keyboard, or stop. Only on this screen; no
    /// program is resized by it unless this client owns the block's size.
    /// False when there is no tab on screen.
    pub fn zoom(&mut self, view: &SessionView, on: bool) -> bool {
        if self.is_alone(view).is_some() {
            return false;
        }
        let Some(mut now) = self.now(view) else {
            return false;
        };
        now.zoomed = on;
        self.keep(view, &now);
        true
    }

    /// Which block the keyboard goes to in a direction: the shown block of
    /// the spot with the longest shared edge. Give it to [`Self::focus`].
    ///
    /// Never for a request that names a direction: that is
    /// [`SessionView::beside`], which gives everyone the same answer.
    #[must_use]
    pub fn look(&self, view: &SessionView, side: Side) -> Option<BlockKey> {
        if self.is_alone(view).is_some() {
            return None;
        }
        let now = self.now(view)?;
        let stack = nearest(&now.drawn, now.focus, side)?;
        Some(self.in_front(stack, None))
    }

    /// Draw the divider between two blocks at `share` here only: while it is
    /// dragged, or always when the server shares no dividers
    /// ([`super::Rules::shared_dividers`]).
    ///
    /// It lasts until the layout says the same, the two are no longer beside
    /// each other, or [`Self::forget_divider`]: call that when the request to
    /// move it for everyone was refused.
    pub fn set_divider(&mut self, a: BlockKey, b: BlockKey, share: Share) {
        self.forget_divider(a, b);
        self.dividers.push((a, b, share));
    }

    /// Draw it where the layout says.
    pub fn forget_divider(&mut self, a: BlockKey, b: BlockKey) {
        let same = |(x, y, _): &(_, _, _)| (*x, *y) == (a, b) || (*x, *y) == (b, a);
        self.dividers.retain(|divider| !same(divider));
    }

    /// The block shown by itself, if it still is in no tab.
    fn is_alone(&self, view: &SessionView) -> Option<BlockKey> {
        self.alone.filter(|block| {
            let loose = view.block(*block).is_some() && view.tab_of(*block).is_none();
            loose && view.closing(*block).is_none()
        })
    }

    /// What is on screen: the chosen tab, or where its block went.
    fn now(&self, view: &SessionView) -> Option<Now> {
        let chosen = self.tab.and_then(|tab| Some((tab, self.tabs.get(&tab)?)));
        // Nobody types into a tab that is under a block shown by itself.
        if let Some((tab, own)) = chosen.filter(|_| self.is_alone(view).is_none())
            && let Some(went) = view.tab_of(own.focus)
            && went != tab
            && let Some(now) = self.now_in(view, went)
            && now.drawn.holds(own.focus)
        {
            let (focus, zoomed) = (own.focus, own.zoomed);
            return Some(Now {
                focus,
                zoomed,
                ..now
            });
        }
        let kept = self.tab.and_then(|tab| self.now_in(view, tab));
        kept.or_else(|| {
            let order = &view.session().tabs;
            let (left, right) = order.split_at(self.index.min(order.len()));
            let mut near = right.iter().chain(left.iter().rev());
            near.find_map(|tab| self.now_in(view, *tab))
        })
    }

    /// The same for one tab.
    fn now_in(&self, view: &SessionView, tab: TabKey) -> Option<Now> {
        let drawn = view.drawn(tab)?;
        let own = self.tabs.get(&tab);
        let same = own.filter(|own| drawn.holds(own.focus));
        // Whatever it shared its spot with takes over the spot.
        let mates = own.and_then(|own| self.fronts.get(&own.focus));
        let mate = mates.and_then(|front| {
            let mut leaves = drawn.leaves().into_iter();
            leaves.find(|stack| front.behind.iter().any(|mate| stack.holds(*mate)))
        });
        let focus = same
            .map(|own| own.focus)
            .or_else(|| mate.map(|stack| self.in_front(stack, None)))
            .or_else(|| {
                let mut before = own?.before.iter().rev();
                before.find(|block| drawn.holds(**block)).copied()
            })
            .or_else(|| {
                let first = drawn.leaves().first().copied()?;
                Some(self.in_front(first, None))
            })?;
        let zoomed = own.is_some_and(|own| own.zoomed) && (same.is_some() || mate.is_some());
        Some(Now {
            tab,
            drawn,
            focus,
            zoomed,
        })
    }

    /// The block of a stack that is shown.
    fn in_front(&self, stack: &Stack, focus: Option<BlockKey>) -> BlockKey {
        if let Some(focus) = focus.filter(|focus| stack.holds(*focus)) {
            return focus;
        }
        let chosen = stack.blocks().iter().filter_map(|block| {
            let front = self.fronts.get(block)?;
            let same = front.behind.iter().any(|mate| stack.holds(*mate));
            same.then_some((front.chosen, *block))
        });
        chosen
            .max()
            .map_or_else(|| stack.default_front(), |(_, block)| block)
    }

    /// Remember what is on screen as chosen.
    fn keep(&mut self, view: &SessionView, now: &Now) {
        self.tab = Some(now.tab);
        let mut order = view.session().tabs.iter();
        self.index = order.position(|tab| *tab == now.tab).unwrap_or(0);
        let own = self.tabs.entry(now.tab).or_insert_with(|| InTab {
            focus: now.focus,
            zoomed: false,
            before: Vec::new(),
        });
        own.zoomed = now.zoomed;
        if own.focus != now.focus {
            let last = std::mem::replace(&mut own.focus, now.focus);
            own.before.retain(|block| *block != now.focus);
            own.before.push(last);
            let extra = own.before.len().saturating_sub(MOST_BEFORE);
            own.before.drain(..extra);
        }
    }

    /// Put a block in front of its stack from now on. One chosen before it
    /// comes forward again when this one leaves.
    fn choose(&mut self, view: &SessionView, tab: TabKey, block: BlockKey) {
        let stack = view.tab(tab).and_then(|tab| tab.layout.stack_of(block));
        let Some(stack) = stack else {
            return;
        };
        let others = stack.blocks().iter().copied().filter(|b| *b != block);
        let behind: Vec<_> = others.collect();
        if !behind.is_empty() {
            self.choices += 1;
            let chosen = self.choices;
            self.fronts.insert(block, Front { behind, chosen });
        }
    }

    /// Bring every choice up to date with its stack, and drop those whose
    /// block now shares its spot with others.
    fn settle_fronts(&mut self, view: &SessionView) {
        let chosen: Vec<_> = self.fronts.keys().copied().collect();
        for block in chosen {
            let tab = view.tab_of(block);
            let stack = tab.and_then(|tab| view.tab(tab)?.layout.stack_of(block));
            let others: Vec<_> = stack
                .iter()
                .flat_map(|stack| stack.blocks())
                .copied()
                .filter(|other| *other != block)
                .collect();
            let Some(front) = self.fronts.get_mut(&block) else {
                continue;
            };
            if others.iter().any(|other| front.behind.contains(other)) {
                front.behind = others;
            } else {
                self.fronts.remove(&block);
            }
        }
        // The keyboard keeps its block in front, also of a stack it was moved
        // into.
        let focused = self
            .tab
            .and_then(|tab| Some((tab, self.tabs.get(&tab)?.focus)));
        if let Some((tab, focus)) = focused
            && !self.fronts.contains_key(&focus)
        {
            self.choose(view, tab, focus);
        }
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
