//! What a client chose, held against random histories.

use std::collections::BTreeMap;

use phux_client_core::blocks::Screen;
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
                if client.own.focus(view, a) {
                    assert_eq!(client.own.focused(view), Some(a));
                } else {
                    assert_eq!(client.own, before);
                }
            }
            4 => {
                let tab = *self.a.get(&tabs);
                let as_left = client.own.focus_in(view, tab);
                assert_eq!(client.own.show_tab(view, tab), as_left.is_some());
                if let Some((focus, zoomed)) = as_left {
                    let screen = client.own.screen(view).unwrap();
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
                client.own.set_divider(a, b, share);
            }
        }
    }
}

/// The keyboard is with something on screen, and the screen is this session's.
fn is_seen(client: &Client) -> Option<Screen> {
    let view = client.view();
    let screen = client.own.screen(view);
    let focused = client.own.focused(view);
    assert_eq!(screen.as_ref().map(|screen| screen.focus), focused);
    let screen = screen?;
    let shown = screen.shown();
    assert!(shown.contains(&screen.focus), "{screen:?}");
    if screen.zoomed {
        assert_eq!(shown, [screen.focus]);
    }
    for spot in screen.layout.leaves() {
        assert!(spot.strip.contains(&spot.shown));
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
    tabs: BTreeMap<TabKey, (BlockKey, bool)>,
    fronts: BTreeMap<BlockKey, Vec<BlockKey>>,
}

fn held(client: &Client) -> Held {
    let view = client.view();
    let on_screen = client.own.focused(view);
    let mut held = Held {
        screen: client.own.screen(view),
        tabs: BTreeMap::new(),
        fronts: BTreeMap::new(),
    };
    for tab in view.tabs() {
        if let Some(left) = client.own.focus_in(view, tab.key) {
            held.tabs.insert(tab.key, left);
        }
    }
    // Only stacks where the person chose something other than the default
    // say anything about what they chose.
    if let Some(screen) = held.screen.as_ref().filter(|screen| screen.tab.is_some()) {
        // What is closing has a front of its own to come back to.
        let drawn = view.drawn(screen.tab.unwrap()).unwrap();
        for spot in screen.layout.leaves() {
            let stack = drawn.stack_of(spot.shown).unwrap();
            let chosen = stack.default_front() != spot.shown || on_screen == Some(spot.shown);
            if chosen && stack.blocks().len() > 1 {
                held.fronts.insert(spot.shown, stack.blocks().to_vec());
            }
        }
    }
    held
}

fn stack_of(layout: &LayoutNode<Stack>, block: BlockKey) -> Option<&[BlockKey]> {
    layout.stack_of(block).map(Stack::blocks)
}

/// What one commit by someone else may do to them.
fn survived(before: &Held, client: &Client) {
    let view = client.view();
    let after = held(client);
    let stays = |block: BlockKey| view.closing(block).is_none() && view.tab_of(block).is_some();
    if let Some(screen) = &before.screen {
        let (focus, now) = (screen.focus, after.screen.as_ref());
        if stays(focus) {
            // Wherever it went.
            let now = now.unwrap();
            assert_eq!((now.focus, now.zoomed), (focus, screen.zoomed));
            assert_eq!(now.tab, view.tab_of(focus));
        } else if let Some(tab) = screen.tab
            && let Some(now) = now
            && view.drawn(tab).is_some()
        {
            assert_eq!(now.tab, Some(tab), "another tab came up by itself");
        }
    }
    let on_screen = before.screen.as_ref().and_then(|screen| screen.tab);
    for (tab, (focus, zoomed)) in &before.tabs {
        let here = view.tab_of(*focus) == Some(*tab) && stays(*focus);
        // A tab nobody looked at yet starts with what the server puts first.
        let looked_at = client.own.focus_in(view, *tab);
        // The keyboard may have come along into this one.
        let joined = after
            .screen
            .as_ref()
            .is_some_and(|screen| screen.tab == Some(*tab) && on_screen != Some(*tab));
        if here && !joined && (*zoomed || on_screen == Some(*tab)) {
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
            .is_some_and(|screen| screen.focus != *front && company.contains(&screen.focus));
        let visible = after
            .screen
            .as_ref()
            .is_some_and(|screen| screen.tab == Some(tab) && !screen.zoomed);
        if same && visible && !covered_by_keyboard {
            assert!(after.screen.as_ref().unwrap().shown().contains(front));
        }
    }
}

proptest! {
    #[test]
    fn view_state_survives_any_layout_change(deeds in deeds(60), presses in presses()) {
        let (mut host, [session, _]) = small_host();
        let mut client = Client::new(&host, session);
        for (deed, presses) in deeds.iter().zip(&presses) {
            for press in presses {
                press.done(&mut client);
            }
            let before = held(&client);
            let _ = deed.done(&mut host);
            if host.model.session(session).is_none() {
                return Ok(());
            }
            client.listen(&host);
            survived(&before, &client);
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
