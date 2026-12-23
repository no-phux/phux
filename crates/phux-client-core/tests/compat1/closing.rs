//! Closing, and undoing a close.

use phux_client_core::blocks::{LeftWhy, News, Request, State, Told, card, rows};
use phux_core::block::{CloseTarget, PlaceAt, Side};
use phux_core::{EntryRef, ExitPolicy, LayoutNode, ResourceKind, SplitDir, Stamp};
use phux_protocol::wire::frame::{CloseReason, Command};

use crate::client::{Client, block};
use crate::server::Server;

#[test]
fn a_tab_closes_with_its_whole_stack_and_the_session_stays() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    let stack = Request::place(block(b), PlaceAt::Stack { with: block(a) });
    one.does(&mut server, &stack);
    let tab = one.tab_of(a);
    one.does(&mut server, &Request::close(CloseTarget::Tab(tab), 0));
    assert_eq!(one.tabs(), [vec![block(c)]]);
    one.does(
        &mut server,
        &Request::close(CloseTarget::Block(block(c)), 0),
    );
    assert_eq!(one.view().blocks().count(), 0);
    assert!(server.org.session(&work).is_some());
}

#[test]
fn a_close_can_be_undone_until_its_time_is_up() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c] = [server.pane(work), server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    let beside = PlaceAt::Beside {
        block: block(a),
        side: Side::Right,
        share: None,
    };
    one.does(&mut server, &Request::place(block(b), beside));
    let tab = one.tab_of(a);
    let close = Request::close(CloseTarget::Tab(tab), 10_000);
    let done = one.request(&mut server, &close).unwrap();
    let closing = done.closing.unwrap();
    assert_eq!(closing.until, Stamp(11_000));
    // Before and after the server took them out of their tab.
    for _ in 0..2 {
        for key in [a, b] {
            let state = card(one.view(), block(key)).state;
            assert_eq!(state, State::Closing(Stamp(11_000)));
        }
        let listed: Vec<_> = rows(one.view()).iter().map(|row| row.block).collect();
        assert_eq!(listed, [block(c)]);
        one.sync(&server);
        one.matches_a_fresh_read();
    }
    assert!(one.compat.waits());

    one.does(&mut server, &Request::undo_close(Some(closing.close)));
    assert_eq!(one.tabs(), [vec![block(a), block(b)], vec![block(c)]]);
    assert_eq!(one.view().closes().count(), 0);
    let undo = Request::undo_close(Some(closing.close));
    assert_eq!(one.refused(&mut server, &undo), "not_found");

    let done = one.request(&mut server, &close).unwrap();
    one.sync(&server);
    // The newest, and any one of what closes, names all of it.
    let second = one.view().closing(block(b)).unwrap().close;
    assert_ne!(second, done.closing.unwrap().close);
    one.does(&mut server, &Request::undo_close(Some(second)));
    assert_eq!(one.tabs().len(), 2);
    one.request(&mut server, &close).unwrap();
    one.does(&mut server, &Request::undo_close(None));
    assert_eq!((one.tabs().len(), one.compat.waits()), (2, false));

    one.request(&mut server, &close).unwrap();
    one.sync(&server);
    one.compat.clock(Stamp(11_001));
    server.time_is_up();
    one.sync(&server);
    one.matches_a_fresh_read();
    assert_eq!(one.tabs(), [vec![block(c)]]);
    assert_eq!(one.view().closes().count(), 0);
}

/// Then it is wanted, and the server ends the close as well.
#[test]
fn a_close_is_over_when_someone_else_undoes_it() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let mut two = Client::new(&server, work, 2);
    let close = Request::close(CloseTarget::Block(block(a)), 10_000);
    one.request(&mut server, &close).unwrap();
    one.sync(&server);
    assert!(one.view().closing(block(a)).is_some());
    two.request(&mut server, &Request::undo_close(None))
        .unwrap();
    one.sync(&server);
    one.matches_a_fresh_read();
    assert_eq!(one.view().closing(block(a)), None);
    assert_eq!(one.tabs(), [vec![block(a)]]);
}

/// 1.x can't bring back what does not run, so it says so by not waiting.
#[test]
fn a_tab_that_could_not_all_come_back_closes_at_once() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let placed = Some(phux_core::CreatePlacement::NewGroup);
    let kind = ResourceKind::Terminal;
    let ended = server.make(work, kind, None, placed, ExitPolicy::Retain);
    server.exits(ended, 0);
    let mut one = Client::new(&server, work, 1);
    let stack = Request::place(block(ended), PlaceAt::Stack { with: block(a) });
    one.does(&mut server, &stack);
    let tab = one.tab_of(a);
    let close = Request::close(CloseTarget::Tab(tab), 10_000);
    let done = one.does(&mut server, &close);
    assert_eq!(done.closing, None);
    assert_eq!(one.view().blocks().count(), 0);
}

/// An upgrade forgets closes that wait, and what they named runs on.
#[test]
fn a_close_nobody_carries_out_is_over_after_its_time() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let mut told = Told::new();
    one.mirror.news(&mut told);
    let close = Request::close(CloseTarget::Block(block(a)), 1_000);
    let close = one.request(&mut server, &close).unwrap().closing.unwrap();
    one.sync(&server);
    one.compat.clock(Stamp(8_000));
    one.sync(&server);
    assert!(!one.compat.waits());
    assert_eq!(one.view().closing(block(a)), None);
    let (close, target) = (close.close, CloseTarget::Block(block(a)));
    let news = one.mirror.news(&mut told);
    assert_eq!(news, [News::Kept { close, target }]);
}

#[test]
fn a_session_closes_whole_and_comes_back() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let close = |ms| Request::close(CloseTarget::Session(work), ms);
    let empty = Request::close_if_empty(CloseTarget::Session(work));
    assert_eq!(one.refused(&mut server, &empty), "still_running");
    one.request(&mut server, &close(5_000)).unwrap();
    one.sync(&server);
    assert!(one.view().closing(block(a)).is_some());
    one.does(&mut server, &Request::undo_close(None));
    assert_eq!(one.view().closes().count(), 0);
    one.request(&mut server, &close(0)).unwrap();
    one.sync(&server);
    assert!(one.mirror.is_gone());
    assert!(server.org.session(&work).is_none());
}

#[test]
fn a_block_that_only_shows_another_host_leaves_with_its_tab_and_runs_on() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    server.arrange(work, |groups| {
        let far = phux_core::EntryTarget::Satellite {
            host: "studio".to_owned(),
            id: 4,
        };
        let far = LayoutNode::Leaf(EntryRef::new([5; 16], far));
        let left = groups[0].tree.clone();
        groups[0].tree = LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(left),
            right: Box::new(far),
        };
    });
    let mut one = Client::new(&server, work, 1);
    let far = one.tabs()[0][1];
    let tab = one.tab_of(a);
    assert_eq!(one.view().takes_along(CloseTarget::Tab(tab)).stays, [far]);
    one.does(&mut server, &Request::close(CloseTarget::Tab(tab), 0));
    assert_eq!(one.tabs(), Vec::<Vec<_>>::new());
    let named = server.heard.iter().filter_map(|command| match command {
        Command::CloseTabResources { ids } => Some(ids.clone()),
        _ => None,
    });
    let named: Vec<_> = named.collect();
    assert_eq!(named, [vec![phux_protocol::ids::ResourceId::local(1)]]);
    let left = one.view().left();
    assert!(
        left.iter()
            .any(|left| left.block == far && left.why == LeftWhy::Unshown.into())
    );
}

#[test]
fn what_does_not_run_is_dropped() {
    let mut server = Server::new();
    let work = server.session("work");
    let placed = Some(phux_core::CreatePlacement::NewGroup);
    let kind = ResourceKind::Terminal;
    let a = server.make(work, kind, None, placed, ExitPolicy::Retain);
    let mut one = Client::new(&server, work, 1);
    let close = Request::close_if_empty(CloseTarget::Block(block(a)));
    assert_eq!(one.refused(&mut server, &close), "still_running");
    server.exits(a, 0);
    one.sync(&server);
    assert_eq!(one.tabs(), [vec![block(a)]]);
    one.does(&mut server, &close);
    assert_eq!(one.view().blocks().count(), 0);
}

#[test]
fn why_a_block_left_is_said_only_when_1x_said_it() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b, c, d] = [(); 4].map(|()| server.pane(work));
    let mut one = Client::new(&server, work, 1);
    let exited = |one: &mut Client, pane, code, reason| {
        one.compat.closed(&pane, Some(code), None, reason);
    };
    exited(&mut one, server.handle(a), 2, CloseReason::Exited);
    exited(&mut one, server.handle(b), 0, CloseReason::Killed);
    exited(&mut one, server.handle(c), 0, CloseReason::Unknown);
    for key in [a, b, c, d] {
        server.exits(key, 0);
    }
    one.sync(&server);
    one.matches_a_fresh_read();
    let left = one.view().left().iter();
    let left: Vec<_> = left.map(|left| (left.block, left.why.clone())).collect();
    let outcome = phux_core::block::Outcome::Exited { code: 2 }.into();
    let mut said = vec![
        (block(a), LeftWhy::Ended { outcome }.into()),
        (block(b), LeftWhy::Closed.into()),
    ];
    said.sort_by_key(|(key, _)| *key);
    assert_eq!(left, said);
}
