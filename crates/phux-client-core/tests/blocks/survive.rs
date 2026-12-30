//! What a client chose, held against random histories.

use std::collections::{BTreeMap, BTreeSet};

use phux_client_core::blocks::{Own, Screen};
use phux_core::block::{BlockKey, LayoutNode, Share, Side, Stack, TabKey};
use proptest::prelude::*;
use proptest::sample::Index;

use crate::host::Client;
use crate::random::{deeds, small_host};

/// Something the person at a client does.
#[derive(Debug, Clone)]
struct Press {
    kind: u8,
    a: Index,
    b: Index,
}

fn presses() -> impl Strategy<Value = Vec<Vec<Press>>> {
    let press = (0..9_u8, any::<[Index; 2]>()).prop_map(|(kind, [a, b])| Press { kind, a, b });
    let few = prop::collection::vec(press, 0..3);
    prop::collection::vec(few, 60)
}

impl Press {
    fn done(&self, client: &mut Client) {
        let view = client.mirror.view().unwrap();
        let mut blocks: Vec<_> = view.blocks().map(|block| block.key).collect();
        blocks.sort_unstable();
        let tabs: Vec<_> = view.tabs().map(|tab| tab.key).collect();
        if blocks.is_empty() || tabs.is_empty() {
            return;
        }
        let (a, b) = (*self.a.get(&blocks), *self.b.get(&blocks));
        let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
        match self.kind {
            0..4 => {
                let before = client.own.clone();
                let popups = view.popups_of(1);
                if !client.own.focus(view, a) {
                    assert_eq!(client.own, before);
                } else if popups.is_empty() || popups.contains(&a) {
                    assert_eq!(client.own.focused(view), Some(a));
                } else {
                    assert_eq!(under(client).focused(view), Some(a));
                    assert_eq!(client.own.focused(view), before.focused(view));
                }
            }
            4 => {
                let tab = *self.a.get(&tabs);
                let as_left = client.own.screen_in(view, tab);
                let as_left = as_left.map(|screen| (screen.focus, screen.zoomed));
                assert_eq!(client.own.show_tab(view, tab), as_left.is_some());
                if let Some((focus, zoomed)) = as_left {
                    let screen = under(client).screen(view).unwrap();
                    assert_eq!((screen.focus, screen.zoomed), (focus, zoomed));
                }
            }
            5 | 6 => {
                let on = self.b.index(3) > 0;
                client.own.zoom(view, on);
            }
            7 => {
                let side = sides[self.a.index(4)];
                if let Some(to) = client.own.look(view, side) {
                    assert_ne!(client.own.focused(view), Some(to));
                    assert!(client.own.focus(view, to));
                }
            }
            _ => {
                let share = Share::new(1 + u16::try_from(self.a.index(9999)).unwrap()).unwrap();
                client
                    .own
                    .set_divider(client.mirror.view().unwrap(), a, b, share);
            }
        }
    }
}

/// The same client if nothing floated: what is under its popups.
fn under(client: &Client) -> Own {
    let mut own = client.own.clone();
    own.set_client(None);
    own
}

/// The keyboard is with something on screen, and the screen is this session's.
fn is_seen(client: &Client) -> Option<Screen> {
    let view = client.view();
    let screen = client.own.screen(view);
    let focused = client.own.focused(view);
    assert_eq!(screen.as_ref().map(|screen| screen.focus), focused);
    let screen = screen?;
    // No popup of this client is ever out of sight.
    let popups = view.popups_of(1);
    assert!(popups.iter().all(|popup| screen.drawn().contains(popup)));
    assert!(popups.is_empty() || popups.contains(&screen.focus));
    let shown = screen.drawn();
    assert!(shown.contains(&screen.focus), "{screen:?}");
    if screen.zoomed {
        assert_eq!(screen.layout.leaves().len(), 1);
    }
    for spot in screen.layout.leaves() {
        assert!(spot.strip.contains(&spot.member));
        assert!(spot.drawn == spot.member || spot.guests.contains(&spot.drawn));
        assert!(
            spot.guests
                .iter()
                .all(|block| view.closing(*block).is_none())
        );
        assert!(
            spot.strip
                .iter()
                .all(|block| view.closing(*block).is_none())
        );
    }
    if let (Some(tab), false) = (screen.tab, screen.zoomed) {
        let drawn = view.drawn(tab).unwrap();
        let strips = screen
            .layout
            .leaves()
            .into_iter()
            .map(|spot| &spot.strip[..]);
        assert!(strips.eq(drawn.leaves().into_iter().map(Stack::blocks)));
    }
    Some(screen)
}

/// Each tab's keyboard and zoom, and what is in front of each stack that has
/// something behind it.
#[derive(Debug)]
struct Held {
    screen: Option<Screen>,
    /// The block of the layout, what is drawn there, and the zoom.
    tabs: BTreeMap<TabKey, (BlockKey, BlockKey, bool)>,
    /// Those that nobody looks at, where the block that was chosen is closing.
    /// Another only stands in for it, and was never chosen.
    stood_in: Vec<TabKey>,
    fronts: BTreeMap<BlockKey, Vec<BlockKey>>,
    closing: Vec<BlockKey>,
}

fn held(client: &Client) -> Held {
    let view = client.view();
    let member = |screen: &Screen| view.drawn_in(screen.focus).unwrap_or(screen.focus);
    let own = under(client);
    let screen = own.screen(view);
    let on_screen = screen.as_ref().map(member);
    let mut held = Held {
        screen,
        tabs: BTreeMap::new(),
        stood_in: Vec::new(),
        fronts: BTreeMap::new(),
        closing: Vec::new(),
    };
    let blocks = view.blocks().map(|block| block.key);
    held.closing = blocks.filter(|key| view.closing(*key).is_some()).collect();
    for tab in view.tabs() {
        if let Some(left) = own.screen_in(view, tab.key) {
            let member = member(&left);
            held.tabs.insert(tab.key, (member, left.focus, left.zoomed));
            let mates = stack_of(&tab.layout, member).into_iter().flatten();
            let closes = mates.into_iter().any(|mate| held.closing.contains(mate));
            let shown = held.screen.as_ref().and_then(|screen| screen.tab);
            if closes && shown != Some(tab.key) {
                held.stood_in.push(tab.key);
            }
        }
    }
    // Only stacks where the person chose something other than the default
    // say anything about what they chose.
    if let Some(screen) = held.screen.as_ref().filter(|screen| screen.tab.is_some()) {
        // What is closing has a front of its own to come back to.
        let drawn = view.drawn(screen.tab.unwrap()).unwrap();
        for spot in screen.layout.leaves() {
            let stack = drawn.stack_of(spot.member).unwrap();
            let chosen = stack.default_front() != spot.member || on_screen == Some(spot.member);
            if chosen && stack.blocks().len() > 1 {
                held.fronts.insert(spot.member, stack.blocks().to_vec());
            }
        }
    }
    held
}

fn stack_of(layout: &LayoutNode<Stack>, block: BlockKey) -> Option<&[BlockKey]> {
    layout.stack_of(block).map(Stack::blocks)
}

/// What is in front of each stack of each tab now.
fn in_front(client: &Client) -> Vec<BlockKey> {
    let (view, own) = (client.view(), under(client));
    let tabs = view.tabs().filter_map(|tab| own.screen_in(view, tab.key));
    tabs.flat_map(|screen| {
        let spots = screen.layout.leaves().into_iter();
        spots.map(|spot| spot.member).collect::<Vec<_>>()
    })
    .collect()
}

/// What one commit by someone else may do to them. `were_front`: every block
/// that was in front of its stack at some time.
fn survived(before: &Held, were_front: &BTreeSet<BlockKey>, popups: &[BlockKey], client: &Client) {
    let view = client.view();
    let after = held(client);
    // One that had the keyboard was given a spot, and went there with it.
    let settled = after.screen.as_ref().map(|screen| screen.focus);
    if settled.is_some_and(|focus| popups.contains(&focus)) {
        return;
    }
    let member = |block: BlockKey| view.drawn_in(block).unwrap_or(block);
    let stays = |block: BlockKey| {
        let seen = [block, member(block)];
        let open = seen.iter().all(|block| view.closing(*block).is_none());
        open && view.tab_of(member(block)).is_some()
    };
    if let Some(screen) = &before.screen {
        let (focus, now) = (screen.focus, after.screen.as_ref());
        if stays(focus) {
            // Wherever it went.
            let now = now.unwrap();
            assert_eq!(now.focus, focus);
            // One that was in no spot has no zoom to bring.
            assert!(now.zoomed == screen.zoomed || screen.tab.is_none());
            assert_eq!(now.tab, view.tab_of(member(focus)));
        } else if let Some(tab) = screen.tab
            && let Some(now) = now
            && view.drawn(tab).is_some()
        {
            assert_eq!(now.tab, Some(tab), "another tab came up by itself");
        }
    }
    let on_screen = before.screen.as_ref().and_then(|screen| screen.tab);
    for (tab, (spot, focus, zoomed)) in &before.tabs {
        let here = view.tab_of(*spot) == Some(*tab) && stays(*focus) && member(*focus) == *spot;
        // A tab nobody looked at yet starts with what the server puts first.
        let looked_at = client.own.screen_in(view, *tab);
        let looked_at = looked_at.map(|screen| (screen.focus, screen.zoomed));
        // The keyboard may have come along into this one.
        let joined = after
            .screen
            .as_ref()
            .is_some_and(|screen| screen.tab == Some(*tab) && on_screen != Some(*tab));
        // Or an undo gave it back to the block that had it.
        let back = looked_at.is_some_and(|(focus, _)| before.closing.contains(&focus));
        let stood_in = before.stood_in.contains(tab);
        if here && !joined && !back && !stood_in && (*zoomed || on_screen == Some(*tab)) {
            assert_eq!(looked_at, Some((*focus, *zoomed)));
        }
    }
    for (front, mates) in &before.fronts {
        let Some(tab) = view.tab_of(*front).filter(|_| stays(*front)) else {
            continue;
        };
        let layout = view.drawn(tab).unwrap();
        let company = stack_of(&layout, *front).unwrap();
        let same = company.iter().any(|b| b != front && mates.contains(b));
        let covered_by_keyboard = after
            .screen
            .as_ref()
            .map(|screen| member(screen.focus))
            .is_some_and(|focus| focus != *front && company.contains(&focus));
        let visible = after
            .screen
            .as_ref()
            .is_some_and(|screen| screen.tab == Some(tab) && !screen.zoomed);
        if same && visible && !covered_by_keyboard {
            let spots = after.screen.as_ref().unwrap().layout.leaves();
            let spot = spots.iter().find(|spot| spot.strip.contains(front));
            let now = spot.unwrap().member;
            // It may only have stood in for one that was closing, and an undo
            // gave that its place back.
            let back = before.closing.contains(&now) && were_front.contains(&now);
            assert!(now == *front || back, "{now:?} came before {front:?}");
        }
    }
}

proptest! {
    #[test]
    fn view_state_survives_any_layout_change(deeds in deeds(60), presses in presses()) {
        let (mut host, [session, _]) = small_host();
        let mut client = Client::new(&host, session);
        let mut were_front = BTreeSet::new();
        for (deed, presses) in deeds.iter().zip(&presses) {
            for press in presses {
                press.done(&mut client);
            }
            let before = held(&client);
            were_front.extend(in_front(&client));
            let popups = client.view().popups_of(1);
            let _ = deed.done(&mut host);
            if host.model.session(session).is_none() {
                return Ok(());
            }
            client.listen(&host);
            survived(&before, &were_front, &popups, &client);
        }
    }

    #[test]
    fn focus_never_points_at_an_unseen_block(
        deeds in deeds(60),
        presses in presses(),
        lazy in any::<bool>(),
    ) {
        let (mut host, [session, _]) = small_host();
        let mut client = Client::new(&host, session);
        for (deed, presses) in deeds.iter().zip(&presses) {
            for press in presses {
                press.done(&mut client);
                is_seen(&client);
            }
            let _ = deed.done(&mut host);
            if host.model.session(session).is_none() {
                return Ok(());
            }
            if lazy {
                // Even a client that forgets to settle types into nothing
                // it does not show.
                let _ = client.mirror.missed();
                let _ = client.mirror.read(host.read(session).unwrap());
                client.heard = host.sent[&session].len();
                is_seen(&client);
            } else {
                client.listen(&host);
                is_seen(&client);
                client.settle();
                let settled = client.own.clone();
                client.settle();
                prop_assert_eq!(&client.own, &settled, "settling again changed something");
            }
        }
    }
}
