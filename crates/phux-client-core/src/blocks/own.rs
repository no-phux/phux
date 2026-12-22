//! [`Own`]: what one client chose for itself.

use std::collections::BTreeMap;

use phux_core::OperationId;
use phux_core::block::{BlockKey, LayoutNode, Side, Stack, TabKey};
use serde::{Deserialize, Serialize};

use super::card::title;
use super::outcome::Outcome;
use super::screen::{Screen, Spot, nearest};
use super::view::SessionView;

mod fronts;
mod wish;

use fronts::Front;
pub use wish::Then;
use wish::{Moved, Wish};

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
/// [`Self::screen`] gives the keyboard is always something it draws.
///
/// It can be written down and read again, to come back the same after a
/// restart. That is a convenience: when what was written can't be read,
/// start with a new one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    /// A block in no tab, shown by itself or floating over the tab.
    alone: Option<BlockKey>,
    /// Whether that one floats. It is then on screen only as a popup.
    floats: bool,
    tab: Option<TabKey>,
    /// Where that tab was in the order, for when it goes.
    index: usize,
    tabs: BTreeMap<TabKey, InTab>,
    /// Blocks put in front of a stack.
    fronts: BTreeMap<BlockKey, Front>,
    /// Blocks drawn in another's spot, by that one.
    guests: BTreeMap<BlockKey, BlockKey>,
    /// Counts choices, to tell the later of two.
    choices: u64,
    /// Blocks that had the keyboard, the last one last, in any tab.
    used: Vec<BlockKey>,
    /// Dividers that stand elsewhere than the layout says.
    #[serde(skip)]
    dividers: Vec<Moved>,
    /// Where the keyboard goes once that is here.
    #[serde(skip)]
    wish: Option<Wish>,
}

/// One tab's choices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct InTab {
    /// The block of the layout with the keyboard, or whose guest has it.
    focus: BlockKey,
    zoomed: bool,
}

/// Most blocks remembered in [`Own::used`].
const MOST_USED: usize = 256;

/// What the choices come to in a tab as it is now.
struct Now {
    tab: TabKey,
    /// The layout with this client's own dividers.
    layout: LayoutNode<Stack>,
    /// The block of the layout with the keyboard.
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
        self.follow(view);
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
        self.settle_left(view);
        self.settle_fronts(view);
        self.guests
            .retain(|host, guest| view.drawn_in(*guest) == Some(*host));
        self.settle_dividers(view);
        self.settle_wish(view);
        if let Some(focus) = self.focused(view) {
            self.use_block(focus);
        }
    }

    /// What to draw. `None` when the session has nothing to show.
    #[must_use]
    pub fn screen(&self, view: &SessionView) -> Option<Screen> {
        let alone = self.is_alone(view);
        let popup = alone.filter(|block| view.popup_of(*block).is_some());
        let under = || self.draw(view, &self.now(view)?);
        if let Some(floating) = popup
            && let Some(under) = under()
        {
            return Some(Screen {
                floating: Some(floating),
                focus: floating,
                ..under
            });
        }
        let Some(block) = alone else {
            return under();
        };
        Some(Screen {
            tab: None,
            layout: LayoutNode::Leaf(Spot {
                drawn: block,
                member: block,
                strip: vec![block],
                guests: Vec::new(),
            }),
            floating: None,
            focus: block,
            zoomed: false,
        })
    }

    /// Any tab as it would come up here, for a preview, a swipe, or to size
    /// what is in it. `None` when it is not here or all of it is closing.
    #[must_use]
    pub fn screen_in(&self, view: &SessionView, tab: TabKey) -> Option<Screen> {
        self.draw(view, &self.now_in(view, tab)?)
    }

    /// The block that gets what is typed.
    #[must_use]
    pub fn focused(&self, view: &SessionView) -> Option<BlockKey> {
        let alone = self.is_alone(view);
        alone.or_else(|| Some(self.drawn(view, self.now(view)?.focus)))
    }

    /// Show a block and give it the keyboard: its tab, in front of its
    /// stack, and no longer behind another that is zoomed. One that is shown
    /// with another is drawn in that one's spot, a popup floats, and any
    /// other in no tab is shown by itself. False when it is not here or is
    /// closing; [`Self::focus_when_here`] waits for it.
    pub fn focus(&mut self, view: &SessionView, block: BlockKey) -> bool {
        self.wish = None;
        self.go(view, block)
    }

    /// Show a tab as it was left. False when it is not here or all of it is
    /// closing.
    pub fn show_tab(&mut self, view: &SessionView, tab: TabKey) -> bool {
        self.wish = None;
        let Some(now) = self.now_in(view, tab) else {
            return false;
        };
        self.alone = None;
        self.keep(view, &now);
        self.use_block(self.drawn(view, now.focus));
        true
    }

    /// Zoom the spot with the keyboard, or stop. Only on this screen; no
    /// program is resized by it unless this client owns the block's size.
    /// False when no spot of a tab has the keyboard.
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

    /// Which block the keyboard goes to in a direction: the one drawn in the
    /// spot with the longest shared edge. Give it to [`Self::focus`].
    ///
    /// Never for a request that names a direction: that is
    /// [`SessionView::beside`], which gives everyone the same answer.
    #[must_use]
    pub fn look(&self, view: &SessionView, side: Side) -> Option<BlockKey> {
        if self.is_alone(view).is_some() {
            return None;
        }
        let now = self.now(view)?;
        let stack = nearest(&now.layout, now.focus, side)?;
        Some(self.drawn(view, self.in_front(stack, None)))
    }

    /// The block that had the keyboard before this one and can have it again.
    #[must_use]
    pub fn last_block(&self, view: &SessionView) -> Option<BlockKey> {
        let focused = self.focused(view);
        let mut used = self.used.iter().rev().copied();
        used.find(|block| {
            let here = view.block(*block).is_some() || view.tab_of(*block).is_some();
            Some(*block) != focused && here && view.closing(*block).is_none()
        })
    }

    /// The tab that was used before this one and is still here.
    #[must_use]
    pub fn last_tab(&self, view: &SessionView) -> Option<TabKey> {
        let on_screen = self.now(view).map(|now| now.tab);
        let mut used = self.used.iter().rev();
        used.find_map(|block| {
            let tab = tab_with(view, *block).filter(|tab| Some(*tab) != on_screen)?;
            view.drawn(tab).map(|_| tab)
        })
    }

    /// What to call a tab: its name, else the title of the block that has the
    /// keyboard in it here. For showing only; never send it back as a name.
    #[must_use]
    pub fn tab_title(&self, view: &SessionView, tab: TabKey) -> String {
        let record = view.tab(tab);
        let name = record.and_then(|tab| tab.name.clone());
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            return name;
        }
        let focus = self
            .now_in(view, tab)
            .map(|now| self.drawn(view, now.focus));
        let first = || record?.blocks().next();
        let block = focus.or_else(first);
        block.map_or_else(String::new, |block| title(view, block))
    }

    /// Show a block, wherever it is. Nothing the person did, so what they
    /// wait for stays.
    fn go(&mut self, view: &SessionView, block: BlockKey) -> bool {
        if view.closing(block).is_some() {
            return false;
        }
        let host = view.drawn_in(block);
        let member = host.unwrap_or(block);
        let Some(tab) = view.tab_of(member) else {
            let here = view.block(block).is_some();
            if here {
                self.alone = Some(block);
                self.floats = view.popup_of(block).is_some();
                self.use_block(block);
            }
            return here;
        };
        let Some(mut now) = self.now_in(view, tab) else {
            return false;
        };
        if !now.layout.holds(member) {
            return false;
        }
        self.alone = None;
        let same_spot = now
            .layout
            .stack_of(now.focus)
            .is_some_and(|s| s.holds(member));
        now.zoomed &= same_spot;
        now.focus = member;
        self.keep(view, &now);
        self.choose(view, tab, member);
        if host.is_some() {
            self.guests.insert(member, block);
        } else {
            self.guests.remove(&member);
        }
        self.use_block(block);
        true
    }

    /// Go along with the block that had the keyboard, into a spot of its own
    /// or another's, but not off the screen.
    fn follow(&mut self, view: &SessionView) {
        let was_alone = self.alone.is_some();
        self.alone = self.is_alone(view);
        let last = self.used.last().copied().filter(|last| {
            let seen = tab_with(view, *last).is_some() && view.closing(*last).is_none();
            seen && self.focused(view) != Some(*last)
        });
        let Some(last) = last else {
            return;
        };
        // The zoom goes with it.
        let kept = self.tab.filter(|_| !was_alone);
        let kept = kept.and_then(|tab| self.tabs.get_mut(&tab));
        let zoomed = kept.is_some_and(|kept| std::mem::take(&mut kept.zoomed));
        if self.go(view, last) && !was_alone {
            self.zoom(view, zoomed);
        }
    }

    /// Tabs not on screen whose block is gone: what was behind it has its
    /// spot now. That is only known until the fronts are settled.
    fn settle_left(&mut self, view: &SessionView) {
        let gone = self.tabs.iter().filter(|(tab, own)| {
            let holds = view
                .tab(**tab)
                .is_some_and(|tab| tab.layout.holds(own.focus));
            !holds
        });
        let gone: Vec<_> = gone.map(|(tab, _)| *tab).collect();
        for tab in gone {
            if let Some(now) = self.now_in(view, tab) {
                let (focus, zoomed) = (now.focus, now.zoomed);
                self.tabs.insert(tab, InTab { focus, zoomed });
            }
        }
    }

    /// The block shown by itself or floating, if it still can be.
    fn is_alone(&self, view: &SessionView) -> Option<BlockKey> {
        self.alone.filter(|block| {
            let loose = view.block(*block).is_some() && tab_with(view, *block).is_none();
            let hidden = self.floats && view.popup_of(*block).is_none();
            loose && !hidden && view.closing(*block).is_none()
        })
    }

    /// The block drawn in a member's spot: itself, or the guest chosen here.
    fn drawn(&self, view: &SessionView, member: BlockKey) -> BlockKey {
        let guest = self.guests.get(&member).copied().filter(|guest| {
            view.drawn_in(*guest) == Some(member) && view.closing(*guest).is_none()
        });
        guest.unwrap_or(member)
    }

    /// What is on screen: the chosen tab, or where its block went.
    fn now(&self, view: &SessionView) -> Option<Now> {
        let chosen = self.tab.and_then(|tab| Some((tab, self.tabs.get(&tab)?)));
        // Nobody types into a tab that is under a block shown by itself.
        if let Some((tab, own)) = chosen.filter(|_| self.is_alone(view).is_none())
            && let Some(went) = view.tab_of(own.focus)
            && went != tab
            && let Some(now) = self.now_in(view, went)
            && now.layout.holds(own.focus)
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
            let mut used = self.used.iter().rev();
            used.find_map(|block| self.now_in(view, tab_with(view, *block)?))
        })
        .or_else(|| {
            let order = &view.session().tabs;
            let (left, right) = order.split_at(self.index.min(order.len()));
            let mut near = right.iter().chain(left.iter().rev());
            near.find_map(|tab| self.now_in(view, *tab))
        })
    }

    /// The same for one tab.
    fn now_in(&self, view: &SessionView, tab: TabKey) -> Option<Now> {
        let mut layout = view.drawn(tab)?;
        for divider in &self.dividers {
            // One whose blocks are not both here is about another tab.
            let _ = layout.set_divider(divider.a, divider.b, divider.share);
        }
        let own = self.tabs.get(&tab);
        let same = own.filter(|own| layout.holds(own.focus));
        // Whatever it shared its spot with takes over the spot.
        let mates = own.and_then(|own| self.fronts.get(&own.focus));
        let mate = mates.and_then(|front| {
            let mut leaves = layout.leaves().into_iter();
            leaves.find(|stack| front.behind.iter().any(|mate| stack.holds(*mate)))
        });
        let focus = same
            .map(|own| own.focus)
            .or_else(|| mate.map(|stack| self.in_front(stack, None)))
            .or_else(|| {
                let used = self.used.iter().rev();
                let mut members = used.map(|block| view.drawn_in(*block).unwrap_or(*block));
                members.find(|member| layout.holds(*member))
            })
            .or_else(|| {
                let first = layout.leaves().first().copied()?;
                Some(self.in_front(first, None))
            })?;
        let zoomed = own.is_some_and(|own| own.zoomed) && (same.is_some() || mate.is_some());
        Some(Now {
            tab,
            layout,
            focus,
            zoomed,
        })
    }

    fn draw(&self, view: &SessionView, now: &Now) -> Option<Screen> {
        let mut spots = |stack: &Stack| {
            let seen = !now.zoomed || stack.holds(now.focus);
            seen.then(|| {
                let member = self.in_front(stack, Some(now.focus));
                Spot {
                    drawn: self.drawn(view, member),
                    member,
                    strip: stack.blocks().to_vec(),
                    guests: view.guests_of(member),
                }
            })
        };
        Some(Screen {
            tab: Some(now.tab),
            layout: now.layout.filter_map(&mut spots)?,
            floating: None,
            focus: self.drawn(view, now.focus),
            zoomed: now.zoomed,
        })
    }

    /// Remember a tab as it is now, on screen.
    fn keep(&mut self, view: &SessionView, now: &Now) {
        self.tab = Some(now.tab);
        let mut order = view.session().tabs.iter();
        self.index = order.position(|tab| *tab == now.tab).unwrap_or(0);
        let (focus, zoomed) = (now.focus, now.zoomed);
        self.tabs.insert(now.tab, InTab { focus, zoomed });
    }

    fn use_block(&mut self, block: BlockKey) {
        if self.used.last() == Some(&block) {
            return;
        }
        self.used.retain(|used| *used != block);
        self.used.push(block);
        let extra = self.used.len().saturating_sub(MOST_USED);
        self.used.drain(..extra);
    }
}

/// The tab a block can be seen in: the one that holds it, or whose spot it is
/// drawn in.
fn tab_with(view: &SessionView, block: BlockKey) -> Option<TabKey> {
    view.tab_of(view.drawn_in(block).unwrap_or(block))
}
