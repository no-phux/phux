//! What the choices come to in the session as it is now.

use phux_core::block::{BlockKey, LayoutNode, Stack, TabKey};

use super::{Own, tab_with};
use crate::blocks::screen::{Screen, Spot};
use crate::blocks::view::SessionView;

/// What the choices come to in a tab as it is now.
pub(super) struct Now {
    pub(super) tab: TabKey,
    /// The layout with this client's own dividers.
    pub(super) layout: LayoutNode<Stack>,
    /// The block of the layout with the keyboard.
    pub(super) focus: BlockKey,
    pub(super) zoomed: bool,
}

impl Own {
    /// What is on screen: the chosen tab, or where its block went.
    pub(super) fn now(&self, view: &SessionView) -> Option<Now> {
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
    pub(super) fn now_in(&self, view: &SessionView, tab: TabKey) -> Option<Now> {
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

    pub(super) fn draw(&self, view: &SessionView, now: &Now) -> Option<Screen> {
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
            floating: Vec::new(),
            focus: self.drawn(view, now.focus),
            zoomed: now.zoomed,
        })
    }
}
