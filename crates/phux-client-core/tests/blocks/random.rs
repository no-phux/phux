//! Random histories: whatever happens, and however it arrives, following a
//! session gives what reading it gives.

use phux_client_core::blocks::{
    Activity, Change, Down, DownWhy, Heard, Live, Request, SessionView, rows,
};
use phux_core::block::{
    BlockKey, CloseTarget, Model, NewBlock, Op, Open, Outcome, PlaceAt, Share, Side, TabKey, Why,
};
use phux_core::{OperationId, SessionKey};
use proptest::prelude::*;
use proptest::sample::Index;

use crate::cards::{ask, says};
use crate::host::{Client, Host, SHELL, agent, here, new_block, new_tab, open_op};

/// Something that happens to the host. The numbers pick what it happens to.
#[derive(Debug, Clone)]
pub struct Deed {
    kind: u8,
    a: Index,
    b: Index,
    c: Index,
}

pub fn deeds(most: usize) -> impl Strategy<Value = Vec<Deed>> {
    let deed = (0..KINDS, any::<[Index; 3]>());
    prop::collection::vec(
        deed.prop_map(|(kind, [a, b, c])| Deed { kind, a, b, c }),
        1..most,
    )
}

const KINDS: u8 = 40;

const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Above, Side::Below];

fn pick<T: Copy>(from: &[T], which: Index) -> Option<T> {
    (!from.is_empty()).then(|| from[which.index(from.len())])
}

/// Two sessions with a few blocks.
pub fn small_host() -> (Host, [SessionKey; 2]) {
    let mut host = Host::new();
    let sessions = ["work", "play"].map(|name| host.session(name));
    for session in sessions {
        for _ in 0..3 {
            host.open(SHELL, new_tab(session));
        }
    }
    (host, sessions)
}

impl Deed {
    /// Do it. True when it was carried out; a refusal is as good a history.
    pub fn done(&self, host: &mut Host) -> bool {
        let blocks: Vec<_> = host.model.blocks().map(|block| block.key).collect();
        let tabs: Vec<_> = host.model.tabs().map(|tab| tab.key).collect();
        let sessions: Vec<_> = host.model.sessions().map(|session| session.key).collect();
        let closes: Vec<_> = host.model.closes().map(|close| close.close).collect();
        let session = pick(&sessions, self.c).unwrap();
        let (Some(a), Some(b)) = (pick(&blocks, self.a), pick(&blocks, self.b)) else {
            return host.ask(self.opens(None, new_tab(session))).is_ok();
        };
        let Some(tab) = pick(&tabs, self.a) else {
            return host
                .ask(Request::place(a, new_tab(session)).op().clone())
                .is_ok();
        };
        if self.kind >= 30 {
            self.changes_live(host, a);
            return true;
        }
        if let Some(op) = self.report(host, a, pick(&closes, self.b)) {
            return host.report(op);
        }
        // Two blocks a divider may well be between.
        let across = host.model.tab_of(a).and_then(|tab| {
            let last = tab.blocks().last().filter(|last| *last != a)?;
            Some((a, last))
        });
        host.ask(self.request([a, b], across, tab, session)).is_ok()
    }

    fn opens(&self, seen_in: Option<BlockKey>, at: PlaceAt) -> Op {
        let n = self.b.index(1000);
        let block = match n % 4 {
            0 => NewBlock {
                runs_in: seen_in.map(here),
                ..agent(&format!("agent-{n}"))
            },
            1 => NewBlock {
                bound_to: seen_in,
                ..new_block(SHELL)
            },
            _ => new_block(SHELL),
        };
        open_op(block, at)
    }

    fn somewhere(&self, by: BlockKey, session: SessionKey) -> PlaceAt {
        match self.c.index(8) {
            0 => new_tab(session),
            1 => PlaceAt::Stack { with: by },
            2 => PlaceAt::Detached {
                session,
                why: Why::ShownWith { block: by },
            },
            3 => PlaceAt::Detached {
                session,
                why: match self.a.index(2) {
                    0 => Why::Hidden,
                    _ => Why::Popup {
                        client: "1".to_owned(),
                    },
                },
            },
            n => PlaceAt::Beside {
                block: by,
                side: SIDES[n - 4],
                share: None,
            },
        }
    }

    fn request(
        &self,
        [a, b]: [BlockKey; 2],
        across: Option<(BlockKey, BlockKey)>,
        tab: TabKey,
        session: SessionKey,
    ) -> Op {
        let share = Share::new(1 + u16::try_from(self.c.index(9999)).unwrap()).unwrap();
        let undo_for = if self.c.index(2) == 0 { 0 } else { 5000 };
        let name = (self.b.index(3) > 0).then(|| format!("name {}", self.b.index(9)));
        let request = match self.kind {
            0..4 => return self.opens(Some(a), self.somewhere(b, session)),
            4..12 => Request::place(a, self.somewhere(b, session)),
            12 | 13 => Request::swap(a, b),
            14 | 15 => {
                let (a, b) = across.unwrap_or((a, b));
                Request::divider(a, b, share)
            }
            16 | 17 => Request::bring_forward(a),
            18 => Request::rename_block(a, name),
            19 => Request::rename_tab(tab, name),
            20 => Request::lock_tab(tab, self.b.index(2) == 0),
            21 | 22 => {
                let index = u16::try_from(self.b.index(6)).unwrap();
                Request::move_tab(tab, session, index)
            }
            23 | 24 => Request::close(CloseTarget::Block(a), undo_for),
            25 => Request::close(CloseTarget::Tab(tab), undo_for),
            26 => Request::undo_close(None),
            _ => {
                let rare = self.a.index(8) == 0;
                let target = CloseTarget::Session(session);
                if rare {
                    Request::close(target, undo_for)
                } else {
                    Request::rename_session(session, format!("s{}", self.b.index(99)))
                }
            }
        };
        request.op().clone()
    }

    /// What only the server says.
    fn report(&self, host: &mut Host, a: BlockKey, close: Option<OperationId>) -> Option<Op> {
        if self.kind == 28 {
            let close = close?;
            host.now += 10_000;
            return Some(Op::CloseExpired { close });
        }
        if self.kind != 29 {
            return None;
        }
        let run = host.model.block(a)?.run.as_ref()?.id;
        Some(if self.b.index(2) == 0 {
            Op::RunStarted {
                block: a,
                run,
                generation: phux_core::block::CreatorGeneration(3),
                proc: None,
            }
        } else {
            Op::RunEnded {
                block: a,
                run,
                outcome: Outcome::Exited { code: 0 },
                why: None,
            }
        })
    }

    fn changes_live(&self, host: &mut Host, a: BlockKey) {
        let n = self.b.index(4);
        host.now(a, |live: &mut Live| match self.kind % 4 {
            0 => {
                let mut status = says(&format!("title {n}"));
                status.activity = if n == 0 {
                    Activity::NeedsYou.into()
                } else {
                    Activity::Idle.into()
                };
                live.status = Some(status);
            }
            1 => live.asks.retain(|ask| ask.id.len() != n + 1),
            2 => {
                let id = "?".repeat(n + 1);
                let old = live.asks.iter_mut().find(|ask| ask.id == id);
                match old {
                    Some(old) => old.revision += 1,
                    None => live.asks.push(ask(&id)),
                }
            }
            _ => {
                live.down = (n > 1).then(|| Down {
                    why: DownWhy::CreatorAway.into(),
                    note: None,
                    again: None,
                });
            }
        });
    }
}

/// Everything true of any view, checked against core's own model.
fn agrees(host: &Host, view: &SessionView) {
    let session = view.session().key;
    let model = &host.model;
    let mut listed = Vec::new();
    for row in rows(view) {
        assert_eq!(row.tab, model.tab_of(row.block).map(|tab| tab.key));
        listed.push(row.block);
    }
    listed.sort_unstable();
    let members = model.blocks_of(session).map(|block| block.key);
    let mut open: Vec<_> = members.filter(|key| !model.is_closing(*key)).collect();
    open.sort_unstable();
    assert_eq!(listed, open, "every block that stays is listed once");
    for tab in view.tabs() {
        assert_eq!(view.drawn(tab.key), model.drawn(tab.key));
    }
    for block in model.blocks_of(session) {
        assert_eq!(view.place(block.key), model.place(block.key));
        // The way to where it is seen may lead through another session, which
        // only the server can look into.
        let position = model.position(block.key);
        if view.position(block.key) != position {
            assert!(leads_out(model, block.key), "it is seen at {position:?}");
            continue;
        }
        for side in SIDES {
            let ours = view.beside(block.key, side).map(|beside| match beside {
                phux_client_core::blocks::Beside::Nothing => Vec::new(),
                phux_client_core::blocks::Beside::One(block) => vec![block],
                phux_client_core::blocks::Beside::Several(blocks) => blocks,
            });
            let theirs = model.neighbors(block.key, side);
            let theirs = theirs.map(|s| s.iter().flat_map(|s| s.blocks().to_vec()).collect());
            assert_eq!(ours, theirs);
        }
    }
}

/// Whether what a block runs in or is shown with, or what that does in turn,
/// is in another session.
fn leads_out(model: &Model, key: BlockKey) -> bool {
    let session = model.block(key).map(|block| block.session);
    let (mut seen, mut next) = (Vec::new(), vec![key]);
    while let Some(key) = next.pop() {
        let Some(block) = model.block(key).filter(|_| !seen.contains(&key)) else {
            continue;
        };
        if Some(block.session) != session {
            return true;
        }
        seen.push(key);
        next.extend(block.runs_in.map(|other| other.block));
        let why = block.detached.as_ref().map(|detached| &detached.why);
        if let Some(Open::Known(Why::ShownWith { block })) = why {
            next.push(*block);
        }
    }
    false
}

fn is_fresh(host: &Host, client: &Client) {
    let Some(read) = host.read(client.session) else {
        return;
    };
    assert!(client.mirror.is_current());
    assert_eq!(*client.view(), SessionView::new(read));
}

/// Turn a commit's changes round, all but the order of what left: that is a
/// list, and the server sends it in its order.
pub fn mix(changes: &mut [Change], by: usize) {
    let is_left = |change: &&mut Change| matches!(change, Change::Left(_));
    let left: Vec<_> = changes
        .iter_mut()
        .filter(is_left)
        .map(|c| c.clone())
        .collect();
    changes.rotate_left(by % changes.len().max(1));
    for (spot, left) in changes.iter_mut().filter(is_left).zip(left) {
        *spot = left;
    }
}

/// How a message gets to a client.
#[derive(Debug, Clone, Copy)]
enum Way {
    Arrives,
    Twice,
    Lost,
    /// Everything before it was reordered within its commit.
    Mixed(usize),
    /// The connection breaks after it.
    Breaks,
}

fn ways() -> impl Strategy<Value = Vec<Way>> {
    let way = prop_oneof![
        8 => Just(Way::Arrives),
        1 => Just(Way::Twice),
        1 => Just(Way::Lost),
        3 => (1..5_usize).prop_map(Way::Mixed),
        1 => Just(Way::Breaks),
    ];
    prop::collection::vec(way, 1..40)
}

proptest! {
    #[test]
    fn view_plus_events_equals_a_fresh_view(deeds in deeds(60)) {
        let (mut host, sessions) = small_host();
        let mut clients = sessions.map(|session| Client::new(&host, session));
        for deed in &deeds {
            let _ = deed.done(&mut host);
            for client in &mut clients {
                if host.model.session(client.session).is_some() {
                    client.listen(&host);
                    is_fresh(&host, client);
                    agrees(&host, client.view());
                }
            }
        }
    }

    #[test]
    fn whatever_is_lost_a_client_ends_with_a_fresh_view(
        deeds in deeds(60),
        ways in ways(),
        slow in 0..4_usize,
    ) {
        let (mut host, [session, _]) = small_host();
        let mut client = Client::new(&host, session);
        // Reads that were asked for and are on their way.
        let mut on_the_way: Vec<(usize, _)> = Vec::new();
        let mut ways = ways.iter().cycle();
        for deed in &deeds {
            let _ = deed.done(&mut host);
            if host.model.session(session).is_none() {
                return Ok(());
            }
            let news = host.sent[&session][client.heard..].to_vec();
            client.heard += news.len();
            for mut update in news {
                let (times, breaks) = match ways.next().unwrap() {
                    Way::Arrives => (1, false),
                    Way::Twice => (2, false),
                    Way::Lost => (0, false),
                    Way::Mixed(by) => {
                        mix(&mut update.changes, *by);
                        (1, false)
                    }
                    Way::Breaks => (1, true),
                };
                let mut heard = Heard::Same;
                for _ in 0..times {
                    heard = match client.mirror.update(update.clone()) {
                        Heard::ReadAgain => Heard::ReadAgain,
                        _ => heard,
                    };
                }
                if breaks {
                    on_the_way.clear();
                    heard = client.mirror.missed();
                }
                if heard == Heard::ReadAgain {
                    on_the_way.push((slow, host.read(session).unwrap()));
                }
            }
            for (left, _) in &mut on_the_way {
                *left = left.saturating_sub(1);
            }
            while on_the_way.first().is_some_and(|(left, _)| *left == 0) {
                let (_, read) = on_the_way.remove(0);
                if client.mirror.read(read) == Heard::ReadAgain {
                    on_the_way.push((slow, host.read(session).unwrap()));
                }
            }
            client.settle();
        }
        while let Some((_, read)) = on_the_way.pop() {
            on_the_way.clear();
            if client.mirror.read(read) == Heard::ReadAgain {
                on_the_way.push((0, host.read(session).unwrap()));
            }
        }
        // One last change of each kind shows whether anything is missing.
        let of_each = host.sent.get(&session).map_or(0, Vec::len);
        host.does(Request::rename_session(session, "last".to_owned()));
        host.something_else(session);
        for last in host.sent[&session][of_each..].iter().cloned() {
            if client.mirror.update(last) == Heard::ReadAgain {
                let _ = client.mirror.read(host.read(session).unwrap());
            }
        }
        is_fresh(&host, &client);
    }
}

#[test]
fn random_histories_do_most_things() {
    use proptest::strategy::ValueTree as _;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut carried_out = [0_u32; KINDS as usize];
    for _ in 0..40 {
        let deeds = deeds(60).new_tree(&mut runner).unwrap().current();
        let (mut host, _) = small_host();
        for deed in &deeds {
            carried_out[usize::from(deed.kind)] += u32::from(deed.done(&mut host));
        }
    }
    assert!(
        carried_out.iter().all(|times| *times > 2),
        "{carried_out:?}"
    );
}

/// What it runs in is in the other session, and runs in a block of this one.
#[test]
fn a_way_through_another_session_is_the_servers_to_know() {
    let (mut host, [work, play]) = small_host();
    let front = host.open(SHELL, new_tab(work));
    let mut helper = |name: &str, runs_in, session| {
        let runs_in = Some(here(runs_in));
        let why = Why::Hidden;
        host.open_block(
            NewBlock {
                runs_in,
                ..agent(name)
            },
            PlaceAt::Detached { session, why },
        )
    };
    let there = helper("there", front, play);
    let back = helper("back", there, work);
    let client = Client::new(&host, work);
    let tab = host.model.tab_of(front).unwrap().key;
    assert_eq!(host.model.position(back), Some((tab, front)));
    assert_eq!(client.view().position(back), None);
    agrees(&host, client.view());
}
