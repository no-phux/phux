//! Random histories, followed by three viewers at once.
//!
//! `PHUX_TEST_EDGE2_HISTORIES` sets how many, and `PHUX_TEST_EDGE2_SEED`
//! picks others.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Block, BlockKey, BlockRef, Claim, CloseTarget, HostKey, NewBlock, OnEnd, Op, Outcome, Party,
    PlaceAt, Reach, Role, Side, TabKey, Why, Withdrawn,
};
use phux_core::{Attrs, SessionKey, SessionLifetime, Stamp};
use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::{Change, HostView, Open, SessionView, UnseenWhat};
use phux_server::edge::{News, Viewer};

use crate::host::{Done, Host, is_shared, new_block, new_tab};
use crate::{facts, follow};

/// xorshift64*: tiny and reproducible.
pub struct Rng(pub u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() >> 33).unwrap() % n.max(1)
    }

    pub fn pick<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.below(all.len())).copied()
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

pub fn env(name: &str, default: u64) -> u64 {
    let set = std::env::var(name).ok();
    set.and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// A name nothing else ever had, so that it can be looked for.
fn a_name(rng: &mut Rng, host: &Host) -> String {
    let kind = ["build", "tests", "notes"][rng.below(3)];
    format!("{kind}-{}-{}", host.now, rng.next())
}

/// A block that may name others in every way one can.
fn a_block(rng: &mut Rng, host: &Host, blocks: &[BlockKey]) -> NewBlock {
    let reach = [Reach::Granted, Reach::OwnerOnly][usize::from(rng.one_in(3))];
    let mut block = new_block(Some(&a_name(rng, host)), reach, None);
    let other = |rng: &mut Rng, n| rng.pick(blocks).filter(|_| rng.one_in(n));
    block.bound_to = other(rng, 4);
    block.runs_in = other(rng, 3).map(|key| reference(host, key));
    block.acts_for = other(rng, 3).map(|key| role(host, key));
    if rng.one_in(3) {
        block.on_end = OnEnd::Keep;
    }
    block
}

const fn reference(host: &Host, block: BlockKey) -> BlockRef {
    BlockRef {
        host: host.model.host(),
        block,
    }
}

fn role(host: &Host, key: BlockKey) -> Role {
    Role::One(Claim {
        party: Party::Block(reference(host, key)),
        label: host.model.block(key).and_then(|block| block.name.clone()),
    })
}

/// Many blocks that come and go, now and then a whole tab of them.
fn a_crowd(rng: &mut Rng, host: &Host) -> Op {
    let crowd = host
        .model
        .tabs()
        .find(|tab| tab.name.as_deref() == Some("crowd"));
    if let Some(crowd) = crowd {
        return Op::Close {
            target: CloseTarget::Tab(crowd.key),
            undo_for_ms: 0,
            only_if_empty: false,
            force: false,
        };
    }
    let reach = [Reach::OwnerOnly, Reach::OwnerOnly, Reach::Granted][rng.below(3)];
    let one = |_| new_block(None, reach, None);
    Op::TabOpen {
        session: host.model.intake(),
        index: None,
        tab: new_tab("crowd", (0..60).map(one).collect()),
    }
}

/// A request that has a fair chance of being allowed.
pub fn any_op(rng: &mut Rng, host: &Host) -> Option<Op> {
    let sessions: Vec<SessionKey> = host.model.sessions().map(|s| s.key).collect();
    let tabs: Vec<TabKey> = host.model.tabs().map(|t| t.key).collect();
    let blocks: Vec<BlockKey> = host.model.blocks().map(|b| b.key).collect();
    let session = rng.pick(&sessions)?;
    let reach = |rng: &mut Rng| [Reach::Granted, Reach::OwnerOnly][usize::from(rng.one_in(3))];
    let name = a_name(rng, host);
    if blocks.len() < 4 || rng.one_in(5) {
        let one = |rng: &mut Rng| a_block(rng, host, &blocks);
        return Some(match rng.below(4) {
            0 => Op::SessionCreate {
                name,
                lifetime: [SessionLifetime::Persistent, SessionLifetime::Ephemeral][rng.below(2)],
                attrs: Attrs::default(),
                tabs: vec![new_tab("main", vec![one(rng), one(rng)])],
            },
            1 => Op::TabOpen {
                session,
                index: Some(0),
                tab: new_tab("main", vec![one(rng)]),
            },
            _ => Op::Open {
                block: Box::new(one(rng)),
                at: place(rng, session, &tabs, &blocks)?,
                on: rng.one_in(5).then(|| HostKey::from_bytes([3; 16])),
            },
        });
    }
    if rng.one_in(8) {
        return settled(host);
    }
    let block = rng.pick(&blocks)?;
    Some(match rng.below(23) {
        20 => Op::SetActsFor {
            block,
            acts_for: role(host, rng.pick(&blocks)?),
        },
        21 => Op::Rebind {
            block,
            bound_to: None,
            runs_in: Some(reference(host, rng.pick(&blocks)?)),
        },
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
            name: Some(name),
            apart: None,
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
        12 => Op::SessionRename { session, name },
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

/// What had yet to end does, here or on another host.
fn settled(host: &Host) -> Option<Op> {
    if let Some(owed) = host.model.owed().next() {
        return Some(Op::OwedSettled {
            host: owed.host,
            block: owed.block,
            close: owed.close,
        });
    }
    let stop = host.model.stops().next()?;
    Some(Op::RunEnded {
        block: stop.block,
        run: stop.run.id,
        outcome: Outcome::Exited { code: 0 },
        why: None,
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
            why: None,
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
            why: rng
                .pick(blocks)
                .filter(|_| rng.one_in(2))
                .map_or(Why::Hidden, |block| Why::ShownWith { block }),
        },
    })
}

/// Someone reports something that is not stored.
fn any_news(rng: &mut Rng, host: &mut Host) -> Option<News> {
    let blocks: Vec<BlockKey> = host.model.blocks().map(|block| block.key).collect();
    let block = rng.pick(&blocks)?;
    let other = rng.pick(&blocks)?;
    let at = Stamp(host.now);
    let (model, live) = (&host.model, &mut host.live);
    let looker = [Viewer::owner(), Viewer::program()][usize::from(rng.one_in(3))];
    let id = ["a", "b"][rng.below(2)];
    let client = [1, 2, 3][rng.below(3)];
    Some(match rng.below(14) {
        0..=3 => {
            let activity = ["idle", "working", "needs_you", "done"][rng.below(4)];
            live.status(model, block, facts::status(activity, id), at)
        }
        4 => {
            let what = [UnseenWhat::Output, UnseenWhat::Bell][rng.below(2)];
            live.happened(model, block, what, at)
        }
        5 => live.ask(model, block, facts::ask(id, at.0)),
        6 => live.ask_over(model, block, &facts::ask(id, 1).id),
        7 if at.0.is_multiple_of(20) => live.typed(model, block, facts::typed(client)),
        7 => live.size(model, block, facts::size(client, 80)),
        8 => {
            let by = (!rng.one_in(3)).then_some(other);
            live.lease(model, block, by.map(|by| facts::lease(model, by)))
        }
        9 => {
            let down = facts::down();
            live.down(model, [block, other], rng.one_in(2).then_some(&down))
        }
        10 => live.showing(model, client, &looker, [block, other].into()),
        11 => {
            let up_to = host.now - 20 + 10 * u64::try_from(rng.below(4)).unwrap();
            live.seen(model, &looker, &facts::looked(model, block, up_to), at)
        }
        12 if rng.one_in(3) => live.client_gone(client),
        12 => live.client(facts::client_line(client, rng.one_in(2))),
        _ if rng.one_in(3) => live.link_gone(HostKey::from_bytes([3; 16])),
        _ => live.link(facts::host_line(3, ["up", "unreachable"][rng.below(2)])),
    })
}

/// One thing that happened, stored or not.
enum Happened {
    Stored(Box<Done>),
    Said(News),
}

impl Happened {
    fn told(&self, host: &Host, viewer: &Viewer<'_>) -> Vec<EventSent> {
        match self {
            Self::Stored(done) => done.told_all(host, viewer),
            Self::Said(news) => news.events(&host.model, &host.live, viewer, None).unwrap(),
        }
    }
}

type Views = BTreeMap<SessionKey, SessionView>;

fn read(host: &Host, viewer: &Viewer<'_>) -> Views {
    let all = host
        .model
        .sessions()
        .filter_map(|session| Some((session.key, host.reads(session.key, viewer)?)));
    all.collect()
}

/// Apply what a viewer is told about one commit. Gives the sessions it must
/// read again.
fn tell(
    views: &mut Views,
    lists: &mut HostView,
    sent: &[EventSent],
    empty: &SessionView,
) -> Vec<SessionKey> {
    let mut missed = Vec::new();
    for group in sent.chunk_by(|a, _| a.more == Some(true)) {
        let Some(key) = group[0].session else {
            follow::apply_host(lists, group);
            continue;
        };
        let key = SessionKey::from_bytes(*key.as_bytes());
        if group[0].event.change == Open::Known(Change::Missed) {
            missed.push(key);
            continue;
        }
        let mut view = views.remove(&key);
        follow::apply(&mut view, group, empty);
        views.extend(view.map(|view| (key, view)));
    }
    missed
}

/// Every block there ever was, by its key and each name it had, and whether
/// one viewer could ever see it.
#[derive(Default)]
struct Secrets(BTreeMap<BlockKey, (BTreeSet<String>, bool)>);

impl Secrets {
    fn learn(&mut self, host: &Host, may: impl Fn(&Block) -> bool) {
        for block in host.model.blocks() {
            let (names, seen) = self.0.entry(block.key).or_default();
            names.extend(block.name.clone());
            *seen |= may(block);
        }
    }

    /// The first thing in `text` that says something of a block the viewer
    /// never saw.
    fn told(&self, text: &str) -> Option<String> {
        let hidden = self.0.iter().filter(|(_, (_, seen))| !seen);
        let mut words = hidden.flat_map(|(key, (names, _))| {
            let names = names.iter().cloned();
            names.chain([key.to_string()])
        });
        words.find(|word| text.contains(word.as_str()))
    }
}

/// The same for what it can't see now, though it once could. It may keep
/// that such a block left.
fn told_now(host: &Host, views: &Views, sees: impl Fn(&Block) -> bool) -> Option<String> {
    let mut views: Vec<_> = views.values().cloned().collect();
    for view in &mut views {
        view.left.clear();
    }
    let text = serde_json::to_string(&views).unwrap();
    let hidden = host.model.blocks().filter(|block| !sees(block));
    let mut words = hidden.flat_map(|block| {
        block
            .name
            .clone()
            .into_iter()
            .chain([block.key.to_string()])
    });
    words.find(|word| text.contains(word.as_str()))
}

/// A view with nothing in it, for a session nobody read before.
fn empty(host: &Host) -> SessionView {
    let view = Host::new().reads(host.model.intake(), &Viewer::owner());
    let mut view = view.expect("the intake session is always there");
    view.view = 0;
    view
}

/// Which sessions someone may see, and which blocks in them.
type Grant<'a> = (&'a dyn Fn(SessionKey) -> bool, &'a dyn Fn(&Block) -> bool);

/// What a viewer who only read once and then applied every event has is what
/// it would read now, and nothing it is told names a block it can't see. For
/// the owner, for a guest who sees half of it, for one who sees few of the
/// shared blocks, and for someone who sees nothing.
#[test]
fn view_plus_events_equals_a_fresh_view() {
    let histories = env("PHUX_TEST_EDGE2_HISTORIES", 6);
    let seed = env("PHUX_TEST_EDGE2_SEED", 1);
    let all = |_: SessionKey| true;
    let odd = |key: SessionKey| !key.as_bytes()[15].is_multiple_of(3);
    let nothing = |_: SessionKey| false;
    let any = |_: &Block| true;
    let few = |block: &Block| is_shared(block) && block.key.as_bytes()[15].is_multiple_of(16);
    let grants: [Grant<'_>; 5] = [
        (&all, &any),
        (&odd, &is_shared),
        (&all, &few),
        (&nothing, &is_shared),
        (&all, &any),
    ];
    let [_, half, some, none, _] = grants.map(|(session, block)| Viewer::only(session, block));
    let viewers = [Viewer::owner(), half, some, none, Viewer::program()];
    let mut carried_out = BTreeMap::new();
    let mut told_of = BTreeMap::new();
    let (mut missed, mut left) = (0, 0);
    for history in 0..histories {
        let mut rng = Rng((seed << 20) + history + 1);
        let mut host = Host::new();
        let empty = empty(&host);
        let mut views = viewers.map(|viewer| read(&host, &viewer));
        let mut lists = viewers.map(|viewer| host.moment().host("studio", &viewer).unwrap());
        let mut secrets = [(); 5].map(|()| Secrets::default());
        let crowded = history % 5 == 0;
        for step in 0..120 {
            host.now += 10;
            let blocks: Vec<_> = host.model.blocks().map(|block| block.key).collect();
            host.asks = rng.pick(&blocks).filter(|_| rng.one_in(2));
            let (said, happened) = if rng.one_in(2) {
                let Some(news) = any_news(&mut rng, &mut host) else {
                    continue;
                };
                (format!("{news:?}"), Happened::Said(news))
            } else {
                let op = if crowded && rng.one_in(2) {
                    Some(a_crowd(&mut rng, &host))
                } else {
                    any_op(&mut rng, &host)
                };
                let Some(op) = op else { continue };
                let said = format!("{op:?}");
                let Ok(done) = host.ask(op) else { continue };
                *carried_out.entry(word(&done)).or_insert(0) += 1;
                (said, Happened::Stored(Box::new(done)))
            };
            let said = format!("history {history}, step {step}: {said}");
            for (n, viewer) in viewers.iter().enumerate() {
                let (views, lists) = (&mut views[n], &mut lists[n]);
                let may = |block: &Block| (grants[n].0)(block.session) && (grants[n].1)(block);
                let sent = happened.told(&host, viewer);
                left += sent.iter().filter(|sent| is_gone(sent)).count();
                let again = tell(views, lists, &sent, &empty);
                let fresh = read(&host, viewer);
                assert!(n == 2 || again.is_empty(), "viewer {n}, {said}");
                for sent in &sent {
                    if let Open::Known(change) = &sent.event.change {
                        *told_of.entry(first_word(change)).or_insert(0) += 1;
                    }
                }
                let fresh_lists = host.moment().host("studio", viewer).unwrap();
                assert_eq!(*lists, fresh_lists, "viewer {n}, {said}");
                missed += again.len();
                for key in again {
                    views.insert(key, fresh[&key].clone());
                }
                if let Some(apart) = apart(views, &fresh) {
                    panic!("viewer {n}, {said}\n{apart}");
                }
                secrets[n].learn(&host, may);
                let events: Vec<_> = sent.iter().map(|sent| &sent.event).collect();
                let text = serde_json::to_string(&(
                    &events,
                    fresh.values().collect::<Vec<_>>(),
                    &fresh_lists,
                ));
                let told = secrets[n].told(&text.unwrap());
                assert_eq!(told, None, "viewer {n}, {said}\n{events:#?}");
                assert_eq!(told_now(&host, &fresh, may), None, "viewer {n}, {said}");
            }
        }
        assert!(views[3].is_empty());
        // The search above finds what is there to find.
        secrets[3].learn(&host, |_| false);
        let whole = serde_json::to_string(&views[0].values().collect::<Vec<_>>());
        assert!(secrets[3].told(&whole.unwrap()).is_some());
    }
    // A history that is always refused would prove nothing.
    assert!(carried_out.len() > 16, "{carried_out:?}");
    // Every kind of change but those about creators, plugins and `SHOW`, and
    // perhaps the rarest one.
    assert!(told_of.len() >= 28, "{} {told_of:?}", told_of.len());
    assert!(missed > 0 && left > 500, "{missed} missed, {left} left");
}

fn is_gone(sent: &EventSent) -> bool {
    matches!(sent.event.change, Open::Known(Change::BlockGone { .. }))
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
    first_word(&done.op)
}

fn first_word(shown: &impl std::fmt::Debug) -> String {
    let shown = format!("{shown:?}");
    shown.split([' ', '(']).next().unwrap().to_owned()
}
