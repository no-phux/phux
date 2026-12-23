//! Several clients, each asking for random things and hearing late.

use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, CloseTarget, PlaceAt, Share, Side, Stack};
use proptest::prelude::*;

use crate::client::{Client, block};
use crate::server::Server;

#[derive(Debug, Clone)]
struct Step {
    who: usize,
    what: u8,
    a: usize,
    b: usize,
    /// Who hears of it at once.
    hear: u8,
}

fn step() -> impl Strategy<Value = Step> {
    (0..3_usize, 0..15_u8, 0..64_usize, 0..64_usize, 0..8_u8).prop_map(|(who, what, a, b, hear)| {
        Step {
            who,
            what,
            a,
            b,
            hear,
        }
    })
}

fn pick<T: Copy>(from: &[T], at: usize) -> Option<T> {
    from.get(at % from.len().max(1)).copied()
}

fn request(client: &Client, step: &Step) -> Option<Request> {
    let session = client.session;
    let blocks: Vec<BlockKey> = client.view().blocks().map(|row| row.key).collect();
    let tabs: Vec<_> = client.view().tabs().map(|tab| tab.key).collect();
    let (a, b) = (pick(&blocks, step.a)?, pick(&blocks, step.b)?);
    let tab = pick(&tabs, step.b)?;
    let index = u16::try_from(step.a % 5).unwrap();
    let side = [Side::Left, Side::Right, Side::Above, Side::Below][step.b % 4];
    let share = Share::new(u16::try_from(step.a * 150 + 7).unwrap()).ok();
    let name = (!step.a.is_multiple_of(3)).then(|| format!("n{}", step.a));
    Some(match step.what {
        0..3 => Request::place(
            a,
            PlaceAt::Beside {
                block: b,
                side,
                share,
            },
        ),
        3 | 4 => Request::place(a, PlaceAt::Stack { with: b }),
        5 => Request::place(a, PlaceAt::Edge { tab, side, share }),
        6 => Request::place(
            a,
            PlaceAt::NewTab {
                session,
                index: Some(index),
                name,
            },
        ),
        7 => Request::hide(a, session),
        8 => Request::swap(a, b),
        9 => Request::rename_tab(tab, name),
        10 => Request::move_tab(tab, session, index),
        11 => Request::bring_forward(a),
        12 => Request::divider(a, b, share?),
        13 => Request::rename_block(a, name),
        _ => Request::close(CloseTarget::Block(a), 0),
    })
}

/// Every block a layout holds, each once.
fn placed(server: &Server, session: phux_core::SessionKey) -> Vec<phux_core::ResourceKey> {
    let groups = server.groups(session).iter();
    let leaves = groups.flat_map(|group| group.tree.leaves().into_iter().cloned());
    let all = leaves.flat_map(|leaf| {
        let entries: Vec<_> = leaf.slot_entries().cloned().collect();
        entries
    });
    let mut all: Vec<_> = all.filter_map(|entry| entry.resource()).collect();
    all.sort_unstable();
    all
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// What each client was told adds up to what a read says, and no block
    /// but those a request names ever loses its place.
    #[test]
    fn nobody_loses_what_another_did(steps in prop::collection::vec(step(), 1..60)) {
        let mut server = Server::new();
        let work = server.session("work");
        for _ in 0..6 {
            server.pane(work);
        }
        let mut clients: Vec<_> = (1..4).map(|n| Client::new(&server, work, n)).collect();
        for step in &steps {
            if step.what == 0 && step.hear == 0 {
                server.pane(work);
            }
            let before = placed(&server, work);
            let Some(request) = request(&clients[step.who], step) else {
                continue;
            };
            let client = &mut clients[step.who];
            let result = client.request(&mut server, &request);
            client.matches_a_fresh_read();
            let after = placed(&server, work);
            let blocks: Vec<_> = client.view().blocks().map(|row| row.key).collect();
            let named = pick(&blocks, step.a);
            let lost = before.iter().filter(|key| !after.contains(key));
            let lost: Vec<_> = lost.map(|key| block(*key)).collect();
            // Only what was hidden or closed may go, and nothing on a refusal.
            let may_go = usize::from(result.is_ok() && matches!(step.what, 7 | 14));
            prop_assert!(lost.len() <= may_go, "{request:?} took {lost:?} of {named:?}");
            let mut once = after.clone();
            once.dedup();
            prop_assert_eq!(&once, &after, "a block in two places");
            for (n, client) in clients.iter_mut().enumerate() {
                if step.hear & (1 << n) != 0 {
                    client.sync(&server);
                    client.matches_a_fresh_read();
                }
            }
        }
        let mut seen = Vec::new();
        for client in &mut clients {
            client.sync(&server);
            client.matches_a_fresh_read();
            seen.push(client.tabs());
            for tab in client.view().tabs() {
                let stacks = tab.layout.leaves();
                prop_assert!(stacks.iter().all(|stack: &&Stack| !stack.blocks().is_empty()));
            }
        }
        prop_assert!(seen.iter().all(|tabs| *tabs == seen[0]));
    }
}
