//! Random histories, followed by three viewers at once.
//!
//! `PHUX_TEST_EDGE2_HISTORIES` raises how many, and `PHUX_TEST_EDGE2_SEED`
//! picks others.

use std::collections::BTreeMap;

use phux_core::block::{
    BlockKey, CloseTarget, OnEnd, Op, Outcome, PlaceAt, Reach, Side, TabKey, Why, Withdrawn,
};
use phux_core::{Attrs, SessionKey, SessionLifetime};
use phux_protocol::v2::SessionView;
use phux_protocol::v2::server::EventSent;
use phux_server::edge2::Viewer;

use crate::follow;
use crate::host::{Done, Host, is_shared, new_block, new_tab};

/// xorshift64*: tiny and reproducible.
struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() >> 33).unwrap() % n.max(1)
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.below(all.len())).copied()
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

fn env(name: &str, default: u64) -> u64 {
    let set = std::env::var(name).ok();
    set.and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// A request that has a fair chance of being allowed.
fn any_op(rng: &mut Rng, host: &Host) -> Option<Op> {
    let sessions: Vec<SessionKey> = host.model.sessions().map(|s| s.key).collect();
    let tabs: Vec<TabKey> = host.model.tabs().map(|t| t.key).collect();
    let blocks: Vec<BlockKey> = host.model.blocks().map(|b| b.key).collect();
    let session = rng.pick(&sessions)?;
    let reach = |rng: &mut Rng| [Reach::Granted, Reach::OwnerOnly][usize::from(rng.one_in(3))];
    let name = ["build", "tests", "notes"][rng.below(3)];
    if blocks.len() < 4 || rng.one_in(5) {
        let one = |rng: &mut Rng| new_block(Some(name), reach(rng), None);
        return Some(match rng.below(4) {
            0 => Op::SessionCreate {
                name: format!("{name} {}", rng.below(20)),
                lifetime: [SessionLifetime::Persistent, SessionLifetime::Ephemeral][rng.below(2)],
                attrs: Attrs::default(),
                tabs: vec![new_tab(name, vec![one(rng), one(rng)])],
            },
            1 => Op::TabOpen {
                session,
                index: Some(0),
                tab: new_tab(name, vec![one(rng)]),
            },
            _ => {
                let mut block = one(rng);
                block.bound_to = rng.pick(&blocks).filter(|_| rng.one_in(3));
                if rng.one_in(3) {
                    block.on_end = OnEnd::Keep;
                }
                Op::Open {
                    block: Box::new(block),
                    at: place(rng, session, &tabs, &blocks)?,
                    on: None,
                }
            }
        });
    }
    let block = rng.pick(&blocks)?;
    Some(match rng.below(20) {
        0..=3 => Op::Place {
            block,
            at: place(rng, session, &tabs, &blocks)?,
        },
        4 => Op::Swap {
            a: block,
            b: rng.pick(&blocks)?,
        },
        5 => Op::BlockRename {
            block,
            name: Some(name.to_owned()),
        },
        6 | 7 => Op::SetReach {
            block,
            reach: reach(rng),
        },
        8 => Op::TabRename {
            tab: rng.pick(&tabs)?,
            name: None,
        },
        9 => Op::TabLock {
            tab: rng.pick(&tabs)?,
            locked: rng.one_in(3),
        },
        10 | 11 => Op::TabMove {
            tab: rng.pick(&tabs)?,
            to: session,
            index: 0,
        },
        12 => Op::SessionRename {
            session,
            name: format!("{name} {}", rng.below(20)),
        },
        13 => Op::SetFront { block },
        14 => Op::UndoClose { close: None },
        15 => Op::CloseExpired {
            close: host.model.closes().next()?.close,
        },
        16 | 17 => over(rng, host, block)?,
        _ => Op::Close {
            target: match rng.below(8) {
                0 => CloseTarget::Session(session),
                1 | 2 => CloseTarget::Tab(rng.pick(&tabs)?),
                _ => CloseTarget::Block(block),
            },
            undo_for_ms: [0, 0, 5000][rng.below(3)],
            only_if_empty: false,
            force: false,
        },
    })
}

fn over(rng: &mut Rng, host: &Host, block: BlockKey) -> Option<Op> {
    let run = host.model.block(block)?.run.as_ref()?.id;
    Some(match rng.below(4) {
        0 => Op::Withdraw {
            block,
            why: [Withdrawn::Archived, Withdrawn::NotShared][rng.below(2)].clone(),
        },
        _ => Op::RunEnded {
            block,
            run,
            outcome: Outcome::Exited { code: 1 },
        },
    })
}

fn place(
    rng: &mut Rng,
    session: SessionKey,
    tabs: &[TabKey],
    blocks: &[BlockKey],
) -> Option<PlaceAt> {
    let side = [Side::Left, Side::Right, Side::Above, Side::Below][rng.below(4)];
    Some(match rng.below(6) {
        0 => PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        },
        1 | 2 => PlaceAt::Beside {
            block: rng.pick(blocks)?,
            side,
            share: None,
        },
        3 => PlaceAt::Stack {
            with: rng.pick(blocks)?,
        },
        4 => PlaceAt::Edge {
            tab: rng.pick(tabs)?,
            side,
            share: None,
        },
        _ => PlaceAt::Detached {
            session,
            why: Why::Hidden,
        },
    })
}

type Views = BTreeMap<SessionKey, SessionView>;

fn read(host: &Host, viewer: &Viewer<'_>) -> Views {
    let all = host.model.sessions().filter_map(|session| {
        let view = host.moment().session(session.key, viewer).unwrap()?;
        Some((session.key, view))
    });
    all.collect()
}

/// Apply what a viewer is told about one commit.
fn tell(views: &mut Views, sent: &[EventSent], empty: &SessionView) {
    for group in sent.chunk_by(|a, _| a.more == Some(true)) {
        let key = group[0].session.unwrap();
        let key = SessionKey::from_bytes(*key.as_bytes());
        let mut view = views.remove(&key);
        follow::apply(&mut view, group, empty);
        views.extend(view.map(|view| (key, view)));
    }
}

/// A view with nothing in it, for a session nobody read before.
fn empty(host: &Host) -> SessionView {
    let view = Host::new()
        .moment()
        .session(host.model.intake(), &Viewer::owner());
    let mut view = view.unwrap().expect("the intake session is always there");
    view.view = 0;
    view
}

/// What a viewer who only read once and then applied every event has is what
/// it would read now. For the owner, for a guest who sees half of it, and for
/// someone who sees nothing.
#[test]
fn view_plus_events_equals_a_fresh_view() {
    let histories = env("PHUX_TEST_EDGE2_HISTORIES", 25);
    let seed = env("PHUX_TEST_EDGE2_SEED", 1);
    let odd = |key: SessionKey| !key.as_bytes()[15].is_multiple_of(3);
    let nothing = |_: SessionKey| false;
    let viewers = [
        Viewer::owner(),
        Viewer {
            sees_session: &odd,
            sees_block: &is_shared,
        },
        Viewer {
            sees_session: &nothing,
            sees_block: &is_shared,
        },
    ];
    let mut carried_out = BTreeMap::new();
    for history in 0..histories {
        let mut rng = Rng((seed << 20) + history + 1);
        let mut host = Host::new();
        let empty = empty(&host);
        let mut views = viewers.map(|viewer| read(&host, &viewer));
        for step in 0..60 {
            host.now += 10;
            let Some(op) = any_op(&mut rng, &host) else {
                continue;
            };
            let said = format!("history {history}, step {step}: {op:?}");
            let Ok(done) = host.ask(op) else { continue };
            *carried_out.entry(word(&done)).or_insert(0) += 1;
            for (viewer, views) in viewers.iter().zip(&mut views) {
                let sent = done.told(&host, viewer);
                tell(views, &sent, &empty);
                let fresh = read(&host, viewer);
                if let Some(apart) = apart(views, &fresh) {
                    panic!("{said}\n{apart}");
                }
            }
        }
        assert!(views[2].is_empty());
    }
    // A history that is always refused would prove nothing.
    assert!(carried_out.len() > 14, "{carried_out:?}");
}

/// The first records in which two sets of views differ, one above the other.
fn apart(told: &Views, fresh: &Views) -> Option<String> {
    if told == fresh {
        return None;
    }
    let lines = |views: &Views| format!("{views:#?}").lines().map(str::to_owned).collect();
    let (told, fresh): (Vec<String>, Vec<String>) = (lines(told), lines(fresh));
    let same = told.iter().zip(&fresh).take_while(|(a, b)| a == b).count();
    let near = |lines: &[String]| {
        let from = same.saturating_sub(12);
        lines[from..lines.len().min(same + 6)].join("\n")
    };
    Some(format!("told:\n{}\nfresh:\n{}", near(&told), near(&fresh)))
}

fn word(done: &Done) -> String {
    let shown = format!("{:?}", done.op);
    shown.split([' ', '(']).next().unwrap().to_owned()
}
