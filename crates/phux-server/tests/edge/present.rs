//! What is true and not stored: who is told, and what a person has not seen.

use phux_core::Stamp;
use phux_core::block::{BlockKey, Notices, OnEnd, Op, PlaceAt, Reach, Why};
use phux_protocol::v2::{BlockView, Change, Open, Unseen, UnseenWhat};
use phux_server::edge::{News, Viewer};

use crate::facts;
use crate::host::{Host, PART, is_shared, new_block, session};

const PERSON: Viewer<'static> = Viewer::owner();
const AGENT: Viewer<'static> = Viewer::program();

struct One {
    host: Host,
    session: phux_core::SessionKey,
    block: BlockKey,
}

fn one(reach: Reach) -> One {
    let mut host = Host::new();
    let (session, _) = session(&mut host, "one", &[Reach::OwnerOnly]);
    let mut block = new_block(None, reach, None);
    block.on_end = OnEnd::Keep;
    let at = PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    };
    let block = Box::new(block);
    let done = host
        .ask(Op::Open {
            block,
            at,
            on: None,
        })
        .unwrap();
    One {
        block: done.applied.reply.blocks[0].block,
        host,
        session,
    }
}

impl One {
    fn row(&self, viewer: &Viewer<'_>) -> BlockView {
        let view = self.host.reads(self.session, viewer);
        let key = self.block.to_string();
        let mut rows = view.unwrap().blocks.into_iter();
        rows.find(|row| row.block.key.to_string() == key).unwrap()
    }

    fn unseen(&self, viewer: &Viewer<'_>) -> Option<UnseenWhat> {
        let unseen: Option<Unseen> = self.row(viewer).unseen.map(|unseen| unseen.known);
        unseen.and_then(|unseen| unseen.what.known().copied())
    }

    fn count(&self, viewer: &Viewer<'_>) -> (u32, u32) {
        let host = self.host.moment().host("studio", viewer).unwrap();
        let mut lines = host.sessions.iter();
        let line = lines.find(|line| line.session.name == "one").unwrap();
        (line.needs_you, line.unseen)
    }

    fn says(&mut self, activity: &str, at: u64) -> News {
        let status = facts::status(activity, "");
        self.host
            .live
            .status(&self.host.model, self.block, status, Stamp(at))
    }

    fn rings(&mut self, at: u64) -> News {
        let (model, live) = (&self.host.model, &mut self.host.live);
        live.happened(model, self.block, UnseenWhat::Bell, Stamp(at))
    }

    fn looks(&mut self, viewer: &Viewer<'_>, up_to: u64, now: u64) -> News {
        let looked = facts::looked(&self.host.model, self.block, up_to);
        let (model, live) = (&self.host.model, &mut self.host.live);
        live.seen(model, viewer, &looked, Stamp(now))
    }

    fn shows(&mut self, client: u32, viewer: &Viewer<'_>, visible: bool) -> News {
        let blocks = visible.then_some(self.block).into_iter().collect();
        let (model, live) = (&self.host.model, &mut self.host.live);
        live.showing(model, client, viewer, blocks)
    }

    fn marks(&mut self, viewer: &Viewer<'_>, at: u64) -> News {
        let (model, live) = (&self.host.model, &mut self.host.live);
        live.mark_unseen(model, viewer, &[self.block], Stamp(at))
    }

    fn told(&self, news: &News, viewer: &Viewer<'_>) -> Vec<Change> {
        let sent = news.events(&self.host.model, &self.host.live, viewer, None);
        let known = sent
            .unwrap()
            .into_iter()
            .map(|sent| match sent.event.change {
                Open::Known(change) => change,
                Open::Unknown(change) => panic!("{change}"),
            });
        known.collect()
    }
}

/// Looking on one device clears it on all, and everyone hears of it.
#[test]
fn a_phone_and_a_desktop_share_what_is_unseen() {
    let mut one = one(Reach::Granted);
    let news = one.rings(10);
    let to_person = one.told(&news, &PERSON);
    assert!(
        matches!(to_person[0], Change::Unseen { .. }),
        "{to_person:?}"
    );
    assert_eq!(one.count(&PERSON), (0, 1));
    // The phone (2) shows it, and the desktop (1) shows nothing.
    let _ = one.shows(1, &PERSON, false);
    let news = one.shows(2, &PERSON, true);
    let cleared = one.told(&news, &PERSON);
    assert!(
        matches!(cleared[0], Change::Unseen { unseen: None, .. }),
        "{cleared:?}"
    );
    assert_eq!((one.unseen(&PERSON), one.count(&PERSON)), (None, (0, 0)));
    // While it is on that screen, nothing in it is unseen.
    let news = one.rings(20);
    assert_eq!(one.told(&news, &PERSON), []);
    let _ = one.shows(2, &PERSON, false);
    let _ = one.rings(30);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
    // A phone that is gone shows nothing any more.
    let _ = one.shows(2, &PERSON, true);
    let _ = one.host.live.client_gone(2);
    let _ = one.rings(40);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
}

/// The mark stays while the block that was marked is still in view, and goes with
/// the next visit.
#[test]
fn what_a_person_marks_is_unseen_until_the_next_visit() {
    let mut one = one(Reach::Granted);
    let _ = one.shows(1, &PERSON, true);
    let news = one.marks(&PERSON, 10);
    let told = one.told(&news, &PERSON);
    assert!(matches!(told[0], Change::Unseen { .. }), "{told:?}");
    // It is no bell and no finish, so no list counts it.
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Output));
    assert_eq!(one.count(&PERSON), (0, 0));
    // The client says again what it draws, as after a change of the keyboard.
    let _ = one.shows(1, &PERSON, true);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Output));
    let _ = one.shows(1, &PERSON, false);
    let _ = one.shows(1, &PERSON, true);
    assert_eq!(one.unseen(&PERSON), None);
    // `phux seen` takes it at once, and an agent marks nothing.
    let _ = one.marks(&PERSON, 20);
    let _ = one.looks(&PERSON, 99, 30);
    assert_eq!(one.unseen(&PERSON), None);
    let _ = one.marks(&AGENT, 40);
    assert_eq!(one.unseen(&PERSON), None);
}

#[test]
fn a_mark_by_hand_never_hides_a_stronger_one() {
    let mut one = one(Reach::Granted);
    let _ = one.rings(10);
    let _ = one.marks(&PERSON, 20);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
}

#[test]
fn an_agent_looking_clears_nothing() {
    let mut one = one(Reach::Granted);
    let news = one.rings(10);
    // It has none of its own, and still gets the number.
    assert_eq!(one.told(&news, &AGENT)[0], Change::Other);
    assert_eq!((one.unseen(&AGENT), one.count(&AGENT)), (None, (0, 0)));
    let _ = one.shows(5, &AGENT, true);
    let _ = one.looks(&AGENT, 99, 99);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
    let _ = one.looks(&PERSON, 99, 99);
    assert_eq!(one.unseen(&PERSON), None);
    // Nor does what it shows count as seen.
    let _ = one.rings(100);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
}

#[test]
fn seen_in_the_future_clears_only_until_now() {
    let mut one = one(Reach::Granted);
    let _ = one.rings(50);
    // What it saw was older than the last one.
    let _ = one.looks(&PERSON, 49, 60);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
    // A clock that runs ahead: this happened after the server's own now.
    let _ = one.looks(&PERSON, 9999, 49);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
    let _ = one.looks(&PERSON, 9999, 50);
    assert_eq!(one.unseen(&PERSON), None);
    let _ = one.rings(51);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Bell));
}

#[test]
fn a_weaker_thing_never_hides_a_stronger_one() {
    let mut one = one(Reach::Granted);
    let _ = one.says("working", 1);
    let _ = one.says("done", 2);
    let _ = one.rings(3);
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Finished));
    assert_eq!(one.row(&PERSON).unseen.unwrap().since.0, 2);
}

/// Only what the server saw working can finish.
#[test]
fn what_a_creator_says_first_is_not_a_finish() {
    let mut one = one(Reach::Granted);
    let _ = one.says("done", 1);
    assert_eq!(
        (one.row(&PERSON).finished, one.unseen(&PERSON)),
        (None, None)
    );
    let _ = one.says("needs_you", 2);
    assert_eq!(one.count(&PERSON), (1, 0));
    let news = one.says("done", 3);
    assert_eq!(one.row(&PERSON).finished.unwrap().0, 3);
    let told = one.told(&news, &AGENT);
    assert!(
        told.iter()
            .any(|change| matches!(change, Change::Finished { .. }))
    );
    assert_eq!(one.count(&PERSON), (0, 1));
    // Another run starts over: it says nothing yet, and asks nothing.
    let _ = one.says("working", 4);
    let ask = facts::ask("a", 1);
    let _ = one.host.live.ask(&one.host.model, one.block, ask);
    let row = one.host.model.block(one.block).unwrap();
    let (run, block) = (row.run.as_ref().unwrap().id, one.block);
    let outcome = phux_core::block::Outcome::Exited { code: 0 };
    one.host
        .ask(Op::RunEnded {
            block,
            run,
            outcome,
            why: None,
        })
        .unwrap();
    assert_eq!(one.row(&PERSON).asks, []);
    let expected = one.host.model.block(block).unwrap().revision;
    let again = Op::RunAgain {
        block,
        expected,
        options_digest: None,
    };
    one.host.ask(again).unwrap();
    let _ = one.says("done", 9);
    assert_eq!(one.row(&PERSON).finished.unwrap().0, 3);
}

/// The lists count what is not `off`. A phone that is away is called by less:
/// a new number there is news too.
#[test]
fn a_silent_block_is_counted_by_how_silent_it_is() {
    let mut one = one(Reach::Granted);
    let block = one.block;
    for (notices, listed, calls, works) in [
        (Notices::On, 1, 1, 1),
        (Notices::UnreadOnly, 1, 0, 1),
        (Notices::Off, 0, 0, 0),
    ] {
        one.host.ask(Op::BlockNotices { block, notices }).unwrap();
        let _ = one.says("needs_you", 1);
        let called = one.host.live.call(&one.host.model);
        assert_eq!(
            (one.count(&PERSON).0, called),
            (listed, calls),
            "{notices:?}"
        );
        let _ = one.says("working", 2);
        let host = &one.host;
        assert_eq!(host.live.counted_working(&host.model), works, "{notices:?}");
        assert_eq!(host.live.working(), 1, "it keeps the computer awake");
    }
}

/// A pane and the session of the agent in it are one to a person.
#[test]
fn a_part_is_counted_and_seen_as_the_block_it_is_bound_to() {
    let mut one = one(Reach::Granted);
    let (pane, session) = (one.block, one.session);
    let mut part = new_block(None, Reach::Granted, Some(pane));
    part.made_by.flavor = PART.parse().unwrap();
    part.on_end = OnEnd::Keep;
    let at = PlaceAt::Detached {
        session,
        why: Why::NoView,
    };
    let (block, on) = (Box::new(part), None);
    let done = one.host.ask(Op::Open { block, at, on }).unwrap();
    let part = done.applied.reply.blocks[0].block;
    let called = |one: &One| one.host.live.call(&one.host.model);
    let working = |one: &One| one.host.live.counted_working(&one.host.model);

    // Whichever says that it waits, and when both do.
    for (says, of) in [(pane, "working"), (part, "needs_you"), (pane, "needs_you")] {
        one.block = says;
        let _ = one.says(of, 1);
        assert_eq!((called(&one), one.count(&PERSON).0), {
            let waits = u32::from(of == "needs_you");
            (waits as usize, waits)
        });
    }
    let _ = one.says("working", 2);
    assert_eq!((called(&one), working(&one)), (1, 1));
    one.block = part;
    let _ = one.says("working", 2);
    assert_eq!((called(&one), working(&one)), (0, 1));

    // What it brings marks the pane alone, until either is looked at.
    let _ = one.says("done", 3);
    assert_eq!((one.unseen(&PERSON), one.count(&PERSON)), (None, (0, 1)));
    one.block = pane;
    assert_eq!(one.unseen(&PERSON), Some(UnseenWhat::Finished));
    one.block = part;
    let _ = one.looks(&PERSON, 3, 4);
    assert_eq!(one.count(&PERSON), (0, 0));
    let _ = one.rings(5);
    assert_eq!(one.count(&PERSON), (0, 1));
    let _ = one.shows(1, &PERSON, true);
    assert_eq!(one.count(&PERSON), (0, 0));
    let _ = one.rings(6);
    one.block = pane;
    let _ = one.rings(6);
    assert_eq!(one.count(&PERSON), (0, 0), "both are on that screen");
}

/// Who may see the part alone has only that to count.
#[test]
fn a_part_of_a_hidden_block_counts_as_itself() {
    let mut one = one(Reach::OwnerOnly);
    let mut part = new_block(None, Reach::Granted, Some(one.block));
    part.made_by.flavor = PART.parse().unwrap();
    let at = PlaceAt::Detached {
        session: one.session,
        why: Why::NoView,
    };
    let (block, on) = (Box::new(part), None);
    let done = one.host.ask(Op::Open { block, at, on }).unwrap();
    one.block = done.applied.reply.blocks[0].block;
    let _ = one.says("needs_you", 1);
    let guest = Viewer::only(&|_| true, &is_shared);
    assert_eq!((one.count(&guest).0, one.count(&PERSON).0), (1, 1));
}

/// Someone who may not see a block only counts.
#[test]
fn news_of_a_hidden_block_is_only_a_number() {
    let mut one = one(Reach::OwnerOnly);
    let guest = Viewer::only(&|_| true, &is_shared);
    let news = one.says("needs_you", 1);
    assert_eq!(one.told(&news, &guest)[0], Change::Other);
    assert_eq!((one.count(&guest), one.count(&PERSON)), ((0, 0), (1, 0)));
    let host = one.host.moment().host("studio", &guest).unwrap();
    assert!(host.clients.is_empty() && host.stops.is_empty());
}
