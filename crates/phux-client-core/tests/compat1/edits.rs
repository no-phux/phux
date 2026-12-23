//! Small changes to the tabs, on a server that only takes a whole layout.

use phux_client_core::blocks::Request;
use phux_core::block::{PlaceAt, Share, Side};
use phux_core::{EntryRef, ExitPolicy, Group, LayoutNode, ResourceKind, SplitDir};
use phux_protocol::wire::frame::{Command, CommandResult, Refusal};

use crate::client::{Client, block};
use crate::server::Server;

const fn beside(other: phux_core::ResourceKey, side: Side) -> PlaceAt {
    PlaceAt::Beside {
        block: block(other),
        side,
        share: None,
    }
}

const fn replaces(command: &Command) -> bool {
    matches!(command, Command::ArrangementReplace { .. })
}

#[test]
fn two_clients_change_two_tabs_and_both_stay() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b] = [server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    let mut two = Client::new(&server, work, 2);
    let (first, second) = (one.tab_of(a), one.tab_of(b));

    // Neither has heard of the other's.
    one.request(
        &mut server,
        &Request::rename_tab(first, Some("one".to_owned())),
    )
    .unwrap();
    two.request(
        &mut server,
        &Request::rename_tab(second, Some("two".to_owned())),
    )
    .unwrap();

    let names: Vec<_> = server.groups(work).iter().map(|g| g.name.clone()).collect();
    assert_eq!(names, [Some("one".to_owned()), Some("two".to_owned())]);
    // Someone else was faster: it read what is there and did the same on it.
    let sent = server.heard.iter().filter(|command| replaces(command));
    assert_eq!(sent.count(), 3);
    for client in [&mut one, &mut two] {
        client.sync(&server);
        client.matches_a_fresh_read();
    }
}

#[test]
fn two_changes_to_one_tab_both_stay() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    let mut two = Client::new(&server, work, 2);

    one.request(
        &mut server,
        &Request::place(block(b), beside(a, Side::Right)),
    )
    .unwrap();
    two.request(
        &mut server,
        &Request::place(block(c), beside(a, Side::Below)),
    )
    .unwrap();

    one.sync(&server);
    assert_eq!(one.tabs(), [vec![block(a), block(c), block(b)]]);
}

#[test]
fn a_change_whose_place_is_gone_does_nothing() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b] = [server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    server.exits(b, 0);
    let before = server.groups(work).to_vec();

    let place = Request::place(block(a), beside(b, Side::Right));
    assert_eq!(one.refused(&mut server, &place), "no_place");
    assert_eq!(server.groups(work), before);
}

#[test]
fn it_gives_up_when_someone_is_always_faster() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, _] = [server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    let tab = one.tab_of(a);
    let operation = one.ask(&Request::rename_tab(tab, Some("mine".to_owned())));
    let mut asked = 0;
    loop {
        let out = one.compat.outgoing();
        let [phux_client_core::blocks::compat1::Send1::Command { command, .. }] = &out[..] else {
            break;
        };
        asked += 1;
        assert!(asked < 50, "it never stops");
        let answer = if replaces(command) {
            CommandResult::Refused(Refusal::Conflict {
                current: phux_protocol::ids::Revision::new(99),
            })
        } else {
            server.answer(command)
        };
        one.compat.answered(operation, answer);
    }
    one.hear();
    let outcome = one.outcomes.pop().unwrap();
    let Err(phux_client_core::blocks::NotDone::Refused(why)) = outcome.result else {
        panic!("{outcome:?}");
    };
    assert_eq!(why.reason, "changed");
}

/// A tab with a stack, a pane that ended and is kept, one of another host,
/// and shares no whole number of them says.
fn crowded(server: &mut Server) -> (phux_core::SessionKey, [phux_core::ResourceKey; 4]) {
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let kept = server.make(work, ResourceKind::Terminal, None, None, ExitPolicy::Retain);
    server.exits(kept, 3);
    server.arrange(work, |groups| {
        let entry = |key, n: u8| EntryRef::member([n; 16], key);
        let mut stack = entry(b, 2);
        stack.tabs = vec![entry(c, 3)];
        stack.shown_at = 1;
        let far = EntryRef::new(
            [5; 16],
            phux_core::EntryTarget::Satellite {
                host: "studio".to_owned(),
                id: 4,
            },
        );
        let split = |dir, ratio, left, right| LayoutNode::Split {
            dir,
            ratio,
            left: Box::new(left),
            right: Box::new(right),
        };
        let tree = split(
            SplitDir::Horizontal,
            1.0 / 3.0,
            LayoutNode::Leaf(entry(a, 1)),
            split(
                SplitDir::Vertical,
                0.123_456,
                LayoutNode::Leaf(stack),
                split(
                    SplitDir::Vertical,
                    0.777_77,
                    LayoutNode::Leaf(entry(kept, 4)),
                    LayoutNode::Leaf(far),
                ),
            ),
        );
        *groups = vec![Group {
            locked: false,
            id: [1; 16],
            name: Some("all".to_owned()),
            tree,
        }];
    });
    (work, [a, b, c, kept])
}

#[test]
fn what_a_change_does_not_name_stays_to_the_bit() {
    let mut server = Server::new();
    let (work, [a, ..]) = crowded(&mut server);
    let new = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let before = server.groups(work).to_vec();

    // Another tab, and then the same one.
    let tab = one.tab_of(new);
    one.does(&mut server, &Request::rename_tab(tab, Some("x".to_owned())));
    assert_eq!(server.groups(work)[0], before[0]);

    one.does(
        &mut server,
        &Request::place(block(new), beside(a, Side::Left)),
    );
    let LayoutNode::Split { ratio, right, .. } = &server.groups(work)[0].tree else {
        panic!("not split");
    };
    let LayoutNode::Split { right: old, .. } = &before[0].tree else {
        panic!("not split");
    };
    assert_eq!((ratio.to_bits(), right), ((1.0_f32 / 3.0).to_bits(), old));
}

/// Two shares can be one to this build and two to a 1.x client.
#[test]
fn a_tab_nobody_touched_is_written_as_it_was() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c, d] = [(); 4].map(|()| server.pane(work));
    server.arrange(work, |groups| {
        let leaf = |at: usize| Box::new(groups[at].tree.clone());
        let split = |ratio, left, right| {
            Box::new(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio,
                left,
                right,
            })
        };
        let tree = *split(0.500_01, split(0.5, leaf(0), leaf(1)), leaf(2));
        groups[0].tree = tree;
        groups.drain(1..3);
    });
    let mut one = Client::new(&server, work, 1);
    let before = server.groups(work)[0].clone();
    let tab = one.tab_of(d);
    one.does(&mut server, &Request::rename_tab(tab, Some("x".to_owned())));
    assert_eq!(server.groups(work)[0], before);
    assert_eq!(one.tabs()[0], [a, b, c].map(block));
}

#[test]
fn a_place_in_the_order_counts_only_tabs_that_are_seen() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b] = [server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    // First, and its record is not known here yet.
    let new = server.pane(work);
    server.arrange(work, |groups| groups.rotate_right(1));
    let key = server.org.session(&work).unwrap().arrangement.unwrap();
    let key = phux_protocol::ids::ArrangementKey::new(*key.as_bytes()).unwrap();
    one.compat.arrangement(server.arrangement(key).unwrap());
    one.hear();
    let tab = one.tab_of(a);
    one.does(&mut server, &Request::move_tab(tab, work, 1));
    assert_eq!(one.tabs(), [new, b, a].map(|key| vec![block(key)]));
}

#[test]
fn a_pane_this_client_never_heard_of_stays_in_its_tab() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let new = server.pane(work);
    // The layout came, and the record did not yet.
    let key = server.org.session(&work).unwrap().arrangement.unwrap();
    let key = phux_protocol::ids::ArrangementKey::new(*key.as_bytes()).unwrap();
    one.compat.arrangement(server.arrangement(key).unwrap());
    one.hear();
    assert_eq!(one.tabs(), [vec![block(a)]]);

    let tab = one.tab_of(a);
    one.does(&mut server, &Request::rename_tab(tab, Some("x".to_owned())));
    assert_eq!(one.tabs(), [vec![block(a)], vec![block(new)]]);
}

#[test]
fn a_block_goes_wherever_it_is_put() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let [a1, b1, c1] = [a, b, c].map(block);
    let mut one = Client::new(&server, work, 1);

    one.does(&mut server, &Request::place(b1, beside(a, Side::Left)));
    assert_eq!(one.tabs(), [vec![b1, a1], vec![c1]]);
    one.does(
        &mut server,
        &Request::place(b1, PlaceAt::Stack { with: c1 }),
    );
    assert_eq!(one.tabs(), [vec![a1], vec![c1, b1]]);
    let tab = one.tab_of(c);
    let front = |one: &Client| {
        let tab = one.view().tab(tab).unwrap();
        tab.layout.stack_of(b1).unwrap().default_front()
    };
    assert_eq!(front(&one), c1);
    one.does(&mut server, &Request::bring_forward(b1));
    assert_eq!(front(&one), b1);
    let edge = PlaceAt::Edge {
        tab,
        side: Side::Above,
        share: Some(Share::new(2_500).unwrap()),
    };
    one.does(&mut server, &Request::place(a1, edge));
    assert_eq!(one.tabs(), [vec![a1, c1, b1]]);
    one.does(&mut server, &Request::swap(a1, b1));
    assert_eq!(one.tabs(), [vec![b1, c1, a1]]);
    let first = PlaceAt::NewTab {
        session: work,
        index: Some(0),
        name: Some("mine".to_owned()),
    };
    let done = one.does(&mut server, &Request::place(a1, first));
    assert_eq!(one.tabs(), [vec![a1], vec![b1, c1]]);
    assert_eq!(done.tabs, [one.tab_of(a)]);
    let name = &one.view().tab(done.tabs[0]).unwrap().name;
    assert_eq!(name.as_deref(), Some("mine"));
    one.does(&mut server, &Request::swap(a1, c1));
    assert_eq!(one.tabs(), [vec![c1], vec![b1, a1]]);
    let share = Share::new(7_001).unwrap();
    one.does(&mut server, &Request::divider(a1, b1, share));
    let LayoutNode::Split { ratio, .. } = &server.groups(work)[1].tree else {
        panic!("not split");
    };
    assert!((ratio - 0.7001).abs() < 1e-6, "{ratio}");
    one.does(&mut server, &Request::hide(a1, work));
    assert_eq!(one.tabs(), [vec![c1], vec![b1]]);
    assert!(one.view().block(a1).unwrap().detached.is_some());
}

#[test]
fn tabs_move_and_lock() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let [a1, b1, c1] = [a, b, c].map(block);
    let mut one = Client::new(&server, work, 1);
    let tab = one.tab_of(a);
    one.does(&mut server, &Request::move_tab(tab, work, 1));
    assert_eq!(one.tabs(), [vec![b1], vec![a1], vec![c1]]);
    one.does(&mut server, &Request::move_tab(tab, work, 9));
    assert_eq!(one.tabs(), [vec![b1], vec![c1], vec![a1]]);

    one.does(&mut server, &Request::lock_tab(tab, true));
    assert!(one.view().tab(tab).unwrap().locked);
    let place = Request::place(a1, beside(b, Side::Right));
    let sent = server.heard.len();
    assert_eq!(one.refused(&mut server, &place), "tab_locked");
    assert_eq!(server.heard.len(), sent, "it knew");
    // Locked by someone else, and this client has not heard.
    let two = one.tab_of(b);
    let group = server.groups(work)[0].id;
    server
        .run(phux_core::Op::ArrangementLock {
            owner: phux_core::ArrangementOwner::Session(work),
            group,
            locked: true,
        })
        .unwrap();
    let place = Request::place(b1, beside(c, Side::Right));
    assert_eq!(one.refused(&mut server, &place), "tab_locked");
    one.sync(&server);
    assert!(one.view().tab(two).unwrap().locked);
}

#[test]
fn a_block_and_a_tab_go_to_another_session() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let there = server.pane(play);
    let mut one = Client::new(&server, work, 1);
    let mut other = Client::new(&server, play, 2);
    one.does(
        &mut server,
        &Request::place(block(b), beside(a, Side::Right)),
    );
    // Nobody told this client that the other session changed since.
    let new = server.pane(play);

    let place = Request::place(block(c), beside(there, Side::Right));
    one.does(&mut server, &place);
    other.sync(&server);
    assert_eq!(
        other.tabs(),
        [vec![block(there), block(c)], vec![block(new)]]
    );
    assert_eq!(one.view().block(block(c)), None);
    let left = one.view().left().last().unwrap();
    let to = phux_client_core::blocks::LeftWhy::Moved { to: Some(play) };
    assert_eq!((left.block, &left.why), (block(c), &to.into()));

    let tab = one.tab_of(a);
    one.does(
        &mut server,
        &Request::rename_tab(tab, Some("pair".to_owned())),
    );
    let done = one.does(&mut server, &Request::move_tab(tab, play, 0));
    other.sync(&server);
    other.matches_a_fresh_read();
    assert_eq!(other.tabs()[0], [block(a), block(b)]);
    assert_eq!(other.tabs().len(), 3);
    let tab = other.view().tab(done.tabs[0]).unwrap();
    assert_eq!(tab.name.as_deref(), Some("pair"));
    assert_eq!(one.view().blocks().count(), 0);
}

#[test]
fn an_undo_takes_back_what_1x_can_undo() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let [a, b] = [server.pane(work), server.pane(work)];
    let there = server.pane(play);
    let mut one = Client::new(&server, work, 1);
    let place = |at| Request::place(block(b), at);
    one.does(
        &mut server,
        &place(PlaceAt::Detached {
            session: play,
            why: phux_core::block::Why::Hidden,
        }),
    );
    let moved = one.outcomes.last().unwrap().operation;
    assert_eq!(one.view().block(block(b)), None);
    one.does(&mut server, &Request::undo(moved));
    assert!(one.view().block(block(b)).is_some());

    // It takes two commands to put it somewhere there, and 1.x undoes one.
    one.does(&mut server, &place(beside(there, Side::Right)));
    let several = one.outcomes.last().unwrap().operation;
    let undo = Request::undo(several);
    assert_eq!(one.refused(&mut server, &undo), "nothing_to_undo");

    let rename = Request::rename_block(block(a), Some("mine".to_owned()));
    one.does(&mut server, &rename);
    let undo = Request::undo(one.outcomes.last().unwrap().operation);
    assert_eq!(one.refused(&mut server, &undo), "not_on_this_server");
}

/// The place was closed while the block was on its way to that session.
#[test]
fn a_block_that_moved_is_never_left_in_no_tab() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let [a, there] = [server.pane(work), server.pane(play)];
    let mut one = Client::new(&server, work, 1);
    let mut other = Client::new(&server, play, 2);
    server.exits(there, 0);
    let place = Request::place(block(a), beside(there, Side::Right));
    one.does(&mut server, &place);
    other.sync(&server);
    assert_eq!(other.tabs(), [vec![block(a)]]);
}
