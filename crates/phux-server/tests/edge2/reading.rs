//! What a viewer may learn, and what it is told first.

use phux_core::block::{CloseTarget, Op, Outcome, PlaceAt, Reach, Withdrawn};
use phux_core::{SessionKey, SessionLifetime};
use phux_protocol::v2::{Change, LeftWhy, Open, SessionView};
use phux_server::edge2::Viewer;

use crate::follow;
use crate::host::{Done, Host, creator, is_shared, new_block, new_tab, session};

fn guest() -> Viewer<'static> {
    Viewer::only(&|_| true, &is_shared)
}

fn read(host: &Host, key: SessionKey, viewer: &Viewer<'_>) -> SessionView {
    host.reads(key, viewer).unwrap()
}

fn close(host: &mut Host, target: CloseTarget) -> Done {
    let close = Op::Close {
        target,
        undo_for_ms: 0,
        only_if_empty: false,
        force: false,
    };
    host.ask(close).unwrap()
}

fn changes(host: &Host, done: &Done, viewer: &Viewer<'_>) -> Vec<Change> {
    let sent = done.told(host, viewer);
    let known = sent.into_iter().map(|sent| match sent.event.change {
        Open::Known(change) => change,
        Open::Unknown(change) => panic!("{change}"),
    });
    known.collect()
}

/// Neither its row, nor its spot, nor that it left, nor its name.
#[test]
fn a_guest_never_learns_of_a_block_it_could_not_see() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "secret", &[Reach::Granted, Reach::OwnerOnly]);
    let hidden = blocks[1].to_string();
    let told = |what: &dyn std::fmt::Debug| format!("{what:?}").contains(&hidden);
    assert!(told(&read(&host, key, &Viewer::owner())));
    assert!(!told(&read(&host, key, &guest())));
    let done = close(&mut host, CloseTarget::Block(blocks[1]));
    assert!(told(&changes(&host, &done, &Viewer::owner())));
    let guests = changes(&host, &done, &guest());
    // That the tab changed can be seen: its number rose.
    assert!(!told(&guests), "{guests:?}");
    let view = read(&host, key, &guest());
    assert!(!told(&view) && view.left.is_empty());
    assert_eq!(read(&host, key, &Viewer::owner()).left.len(), 1);
    // And of one it could see, it hears.
    let done = close(&mut host, CloseTarget::Block(blocks[0]));
    let guests = changes(&host, &done, &guest());
    assert!(
        guests
            .iter()
            .any(|change| matches!(change, Change::BlockGone { left: Some(_), .. }))
    );
}

#[test]
fn a_move_hides_a_session_the_viewer_can_not_see() {
    let mut host = Host::new();
    let (from, blocks) = session(&mut host, "from", &[Reach::Granted, Reach::Granted]);
    let (to, _) = session(&mut host, "to", &[Reach::Granted]);
    let at = PlaceAt::NewTab {
        session: to,
        index: None,
        name: None,
    };
    let block = blocks[0];
    host.ask(Op::Place { block, at }).unwrap();
    let not_to = |key: SessionKey| key != to;
    let half = Viewer::only(&not_to, &|_| true);
    let moved = |viewer: &Viewer<'_>| match &read(&host, from, viewer).left[0].why {
        Open::Known(LeftWhy::Moved { to }) => *to,
        other => panic!("{other:?}"),
    };
    assert_eq!(moved(&half), None);
    let to = phux_protocol::v2::SessionKey::from_bytes(*to.as_bytes());
    assert_eq!(moved(&Viewer::owner()), Some(to));
}

/// They have the same time, so only the order says which comes first.
#[test]
fn blocks_that_leave_together_are_sent_in_the_order_they_are_listed() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "many", &[Reach::Granted; 40]);
    host.ask(Op::TabOpen {
        session: key,
        index: None,
        tab: new_tab("stays", vec![new_block(None, Reach::Granted, None)]),
    })
    .unwrap();
    let tab = host.model.tab_of(blocks[0]).unwrap().key;
    let done = close(&mut host, CloseTarget::Tab(tab));
    let gone = changes(&host, &done, &Viewer::owner());
    let gone: Vec<_> = gone
        .into_iter()
        .filter_map(|change| match change {
            Change::BlockGone { left, .. } => left.map(|left| left.block),
            _ => None,
        })
        .collect();
    assert_eq!(gone.len(), 40);
    let listed = read(&host, key, &Viewer::owner()).left;
    let listed: Vec<_> = listed.iter().map(|left| left.block).collect();
    assert_eq!(listed, gone[8..]);
}

/// A block that went because its run did says how.
#[test]
fn a_block_that_ended_says_how() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "ends", &[Reach::Granted, Reach::Granted]);
    let run = host
        .model
        .block(blocks[0])
        .unwrap()
        .run
        .as_ref()
        .unwrap()
        .id;
    host.ask(Op::RunEnded {
        block: blocks[0],
        run,
        outcome: Outcome::Exited { code: 3 },
        why: None,
    })
    .unwrap();
    let left = &read(&host, key, &Viewer::owner()).left[0];
    let Open::Known(LeftWhy::Ended { outcome }) = &left.why else {
        panic!("{:?}", left.why)
    };
    let exited = phux_protocol::v2::Outcome::Exited { code: 3 };
    assert_eq!(*outcome, exited.into());
}

/// The last thing a client hears of a session is why there is none any more.
#[test]
fn a_session_that_ends_says_how_its_last_block_went() {
    let mut host = Host::new();
    let (session, blocks) = session(&mut host, "ends", &[Reach::Granted]);
    let lifetime = SessionLifetime::Ephemeral;
    host.ask(Op::SessionSetLifetime { session, lifetime })
        .unwrap();
    let run = host.model.block(blocks[0]).unwrap();
    let run = run.run.as_ref().unwrap().id;
    let done = host
        .ask(Op::RunEnded {
            block: blocks[0],
            run,
            outcome: Outcome::Exited { code: 3 },
            why: None,
        })
        .unwrap();
    let told = changes(&host, &done, &Viewer::owner());
    let [
        ..,
        Change::BlockGone {
            left: Some(left), ..
        },
        Change::SessionGone,
    ] = &told[..]
    else {
        panic!("{told:?}")
    };
    let outcome = phux_protocol::v2::Outcome::Exited { code: 3 }.into();
    assert_eq!(left.why, LeftWhy::Ended { outcome }.into());
}

/// The number every event has is the one a read has next.
#[test]
fn every_event_of_a_change_says_which_request_made_it() {
    let mut host = Host::new();
    let (key, _) = session(&mut host, "named", &[Reach::Granted]);
    let before = read(&host, key, &Viewer::owner()).view;
    let name = "other".to_owned();
    let done = host.ask(Op::SessionRename { session: key, name }).unwrap();
    let sent = done.told(&host, &Viewer::owner());
    let [sent] = &sent[..] else {
        panic!("one event")
    };
    assert_eq!(sent.view, Some(before + 1));
    let operation = sent.operation.unwrap();
    assert_eq!(operation.as_bytes(), done.operation.as_bytes());
}

fn names_left(view: &SessionView) -> Vec<Option<&str>> {
    let left = view.left.iter();
    left.map(|left| left.name.as_deref()).collect()
}

#[test]
fn a_name_goes_when_not_shared_comes_late() {
    let mut host = Host::new();
    let (from, blocks) = session(&mut host, "from", &[Reach::Granted; 3]);
    let (to, _) = session(&mut host, "to", &[Reach::Granted]);
    let block = blocks[0];
    let why = phux_core::block::Why::Hidden;
    host.ask(Op::Place {
        block,
        at: PlaceAt::Detached { session: to, why },
    })
    .unwrap();
    let mut told = Some(read(&host, from, &guest()));
    assert_eq!(names_left(told.as_ref().unwrap()), [Some("from-0")]);
    // It is in another session by now, and the first one must forget too.
    let why = Withdrawn::NotShared;
    let done = host.ask(Op::Withdraw { block, why }).unwrap();
    assert_eq!(names_left(&read(&host, to, &guest())), [None]);
    let sent = done.told(&host, &guest());
    let groups = sent.chunk_by(|a, _| a.more == Some(true));
    let groups: Vec<_> = groups.collect();
    let [of_to, of_from] = groups[..] else {
        panic!("{groups:?}")
    };
    assert!(of_to.iter().all(|sent| sent.live.is_none()));
    let empty = told.clone().unwrap();
    follow::apply(&mut told, of_from, &empty);
    assert_eq!(told.unwrap(), read(&host, from, &guest()));

    // One core has no trace of any more, which it refuses to hear about.
    let block = blocks[1];
    close(&mut host, CloseTarget::Block(block));
    let mut told = Some(read(&host, from, &guest()));
    let why = Withdrawn::NotShared;
    assert!(host.ask(Op::Withdraw { block, why }).is_err());
    let other = "acme.other".parse().unwrap();
    let nothing = host.live.not_shared(block, &other);
    let sent = nothing.renamed(&host.model, &host.live, &guest(), None);
    assert_eq!(sent.unwrap(), []);
    let followed = host.live.not_shared(block, &creator());
    let sent = followed.renamed(&host.model, &host.live, &guest(), None);
    follow::apply(&mut told, &sent.unwrap(), &empty);
    let fresh = read(&host, from, &guest());
    assert_eq!(names_left(&fresh), [None, None]);
    assert_eq!(told.unwrap(), fresh);
}

#[test]
fn a_close_that_is_over_says_whether_it_was_undone() {
    let mut host = Host::new();
    let (_, blocks) = session(&mut host, "closing", &[Reach::Granted; 3]);
    let mut over = |block, undo: bool| {
        let close = Op::Close {
            target: CloseTarget::Block(block),
            undo_for_ms: 5000,
            only_if_empty: false,
            force: false,
        };
        let close = host.ask(close).unwrap().operation;
        let op = if undo {
            Op::UndoClose { close: Some(close) }
        } else {
            host.now += 5000;
            Op::CloseExpired { close }
        };
        let done = host.ask(op).unwrap();
        let undone = changes(&host, &done, &Viewer::owner()).into_iter();
        let undone = undone.filter_map(|change| match change {
            Change::ClosingOver { undone, .. } => Some(undone),
            _ => None,
        });
        undone.collect::<Vec<_>>()
    };
    assert_eq!(over(blocks[0], true), [true]);
    assert_eq!(over(blocks[1], false), [false]);
}

#[test]
fn nothing_is_remembered_of_a_session_that_is_gone() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "gone", &[Reach::Granted; 2]);
    close(&mut host, CloseTarget::Block(blocks[0]));
    let remembers = |host: &Host| format!("{:?}", host.live).contains(&key.to_string());
    assert!(remembers(&host));
    close(&mut host, CloseTarget::Session(key));
    assert!(!remembers(&host));
}

/// Every link a row can have, to a block that is hidden and then shown.
#[test]
fn a_link_to_a_hidden_block_says_only_that_there_is_one() {
    let mut host = Host::new();
    let (home, blocks) = session(&mut host, "secret", &[Reach::OwnerOnly]);
    let hidden = blocks[0];
    host.asks = Some(hidden);
    let (key, blocks) = session(&mut host, "open", &[Reach::Granted, Reach::Granted]);
    let block = blocks[0];
    let within = phux_core::block::BlockRef {
        host: host.model.host(),
        block: hidden,
    };
    let runs_in = Some(within);
    host.ask(Op::Rebind {
        block,
        bound_to: None,
        runs_in,
    })
    .unwrap();
    let close = Op::Close {
        target: CloseTarget::Block(blocks[1]),
        undo_for_ms: 5000,
        only_if_empty: false,
        force: false,
    };
    host.ask(close).unwrap();

    let owner = read(&host, key, &Viewer::owner());
    let mut told = Some(read(&host, key, &guest()));
    let secret = [
        hidden.to_string(),
        "secret-0".to_owned(),
        "acme.secret".to_owned(),
    ];
    let names = |view: &SessionView| {
        let text = serde_json::to_string(view).unwrap();
        secret.iter().filter(|word| text.contains(*word)).count()
    };
    assert_eq!(names(&owner), 3);
    let view = told.clone().unwrap();
    assert_eq!(names(&view), 0);
    let row = view.blocks.iter().find(|row| row.block.runs_in.is_some());
    let runs_in = row.unwrap().block.runs_in.unwrap();
    assert_eq!(runs_in.block, phux_protocol::v2::HIDDEN_BLOCK);

    // It is shown, and nothing in this session changed but what is told.
    let empty = view.clone();
    let reach = Reach::Granted;
    let done = host
        .ask(Op::SetReach {
            block: hidden,
            reach,
        })
        .unwrap();
    let mut follow = |host: &Host, done: &Done| {
        let sent = done.told(host, &guest());
        let key = phux_protocol::v2::SessionKey::from_bytes(*key.as_bytes());
        let here: Vec<_> = sent
            .into_iter()
            .filter(|sent| sent.session == Some(key))
            .collect();
        assert!(here.iter().all(|sent| sent.live.is_some()));
        follow::apply(&mut told, &here, &empty);
        told.clone().unwrap()
    };
    let shown = follow(&host, &done);
    assert_eq!(shown, read(&host, key, &guest()));
    // Still without the creator that vouched for it.
    assert_eq!((names(&shown), shown.view), (2, view.view));
    // For the owner nothing changed there, so it only counts.
    let owner = changes(&host, &done, &Viewer::owner());
    assert!(matches!(owner.last(), Some(Change::Other)), "{owner:?}");
    let done = close_all(&mut host, home);
    let gone = follow(&host, &done);
    assert_eq!(gone, read(&host, key, &guest()));
    assert_eq!(names(&gone), 0);
}

fn close_all(host: &mut Host, session: SessionKey) -> Done {
    host.asks = None;
    close(host, CloseTarget::Session(session))
}

/// Hidden blocks that leave push out nothing a guest was told of.
#[test]
fn what_a_guest_saw_leave_stays_however_many_hidden_ones_do() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "busy", &[Reach::Granted, Reach::Granted]);
    close(&mut host, CloseTarget::Block(blocks[0]));
    let count = u32::try_from(phux_server::edge2::MAX_REMEMBERED).unwrap();
    for _ in 0..count / 60 + 2 {
        let hidden = (0..60).map(|_| new_block(None, Reach::OwnerOnly, None));
        let tab = new_tab("crowd", hidden.collect());
        let op = Op::TabOpen {
            session: key,
            index: None,
            tab,
        };
        let tab = host.ask(op).unwrap().applied.reply.tabs[0];
        close(&mut host, CloseTarget::Tab(tab));
    }
    assert_eq!(names_left(&read(&host, key, &guest())), [Some("busy-0")]);
    let followed = host.live.not_shared(blocks[0], &creator());
    let sent = followed.renamed(&host.model, &host.live, &guest(), None);
    assert_eq!(sent.unwrap().len(), 1);
}

/// A row or a close is told again when the only block it names is shown or
/// hidden, whichever session either is in.
#[test]
fn what_names_a_block_is_told_again_when_that_is_shown() {
    let mut host = Host::new();
    let (home, blocks) = session(&mut host, "secret", &[Reach::OwnerOnly, Reach::OwnerOnly]);
    let [with, asks] = blocks[..] else {
        panic!("{blocks:?}")
    };
    let block = Box::new(new_block(Some("inside"), Reach::Granted, None));
    let why = phux_core::block::Why::ShownWith { block: with };
    let at = PlaceAt::Detached { session: home, why };
    host.ask(Op::Open {
        block,
        at,
        on: None,
    })
    .unwrap();
    let (other, blocks) = session(&mut host, "other", &[Reach::Granted, Reach::Granted]);
    host.asks = Some(asks);
    let close = Op::Close {
        target: CloseTarget::Block(blocks[0]),
        undo_for_ms: 5000,
        only_if_empty: false,
        force: false,
    };
    host.ask(close).unwrap();
    host.asks = None;
    for (hidden, key) in [(with, home), (asks, other)] {
        let before = read(&host, key, &guest());
        let mut told = Some(before.clone());
        let reach = Reach::Granted;
        let done = host
            .ask(Op::SetReach {
                block: hidden,
                reach,
            })
            .unwrap();
        let wire = phux_protocol::v2::SessionKey::from_bytes(*key.as_bytes());
        let sent = done.told(&host, &guest()).into_iter();
        let sent: Vec<_> = sent.filter(|sent| sent.session == Some(wire)).collect();
        follow::apply(&mut told, &sent, &before);
        let fresh = read(&host, key, &guest());
        assert_eq!(told.unwrap(), fresh);
        let names = |view: &SessionView| {
            let links = serde_json::to_string(&(&view.closes, &view.blocks[..])).unwrap();
            links.matches(&hidden.to_string()).count()
        };
        assert!(names(&fresh) > names(&before));
    }
}

/// How phux knows who someone is can name a creator or a host the viewer
/// has never heard of. So can the party itself.
#[test]
fn no_creator_or_host_is_named_beside_what_a_guest_sees() {
    use phux_core::block::{Attribution, Evidence, HostKey, OutsideKind, Party};
    let other = "acme.secret";
    let far = HostKey::from_bytes([0x77; 16]);
    let vouched = |by: &str| Evidence::Vouched {
        by: by.parse().unwrap(),
    };
    let outside = |by: &str| Party::Outside {
        creator: by.parse().unwrap(),
        id: "42".parse().unwrap(),
        kind: OutsideKind::Person.into(),
    };
    let own = creator().to_string();
    let relayed = Evidence::Relayed { by: far };
    let cases = [
        (vouched(other), outside(&own), other.to_owned(), false),
        (relayed, outside(&own), far.to_string(), false),
        (vouched(&own), outside(other), other.to_owned(), false),
        (vouched(&own), outside(&own), own.clone(), true),
    ];
    for (evidence, party, secret, stays) in cases {
        let mut host = Host::new();
        host.opener = Some(Attribution {
            party: party.into(),
            evidence: evidence.into(),
            label: None,
        });
        let (key, _) = session(&mut host, "one", &[Reach::Granted]);
        let told = |viewer: &Viewer<'_>| {
            let view = read(&host, key, viewer);
            let block = &view.blocks[0].block;
            serde_json::to_string(&block.started_by).unwrap()
        };
        assert!(told(&Viewer::owner()).contains(&secret));
        assert_eq!(told(&guest()).contains(&secret), stays, "{secret}");
    }
}
