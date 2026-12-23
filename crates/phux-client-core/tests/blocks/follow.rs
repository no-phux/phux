//! One session followed from what the server sends.

use phux_client_core::blocks::{
    At, Beside, Change, Heard, Mirror, Own, Port, Request, SessionView, Step, Torn, Update, rows,
};
use phux_core::OperationId;
use phux_core::block::{BlockRef, CloseTarget, NewBlock, NoPosition, Op, Side, Why};

use crate::host::{
    Client, FAR, Host, SHELL, agent, at, here, new_block, new_tab, nowhere, shell, with,
};

#[test]
fn two_clients_edit_two_tabs_and_both_stay() {
    let (mut host, session, first) = Host::with_shell();
    let second = host.open(SHELL, new_tab(session));
    let (mut one, mut two) = (Client::new(&host, session), Client::new(&host, session));
    let (tab_one, tab_two) = (host.tab(first), host.tab(second));
    // Both decide from what they saw before either did anything.
    let edits = [
        (&one, Request::open(&shell(), at(first, Side::Right), None)),
        (&two, Request::open(&shell(), at(second, Side::Below), None)),
        (&one, Request::rename_tab(tab_one, Some("api".to_owned()))),
        (&two, Request::rename_tab(tab_two, Some("web".to_owned()))),
        (&two, Request::lock_tab(tab_two, true)),
    ];
    for (n, (client, request)) in (0..).zip(edits) {
        assert_eq!(
            client.view().view(),
            host.read(session).unwrap().view - u64::from(n)
        );
        Port::send(&mut host, OperationId::from_bytes([n + 1; 16]), &request).unwrap();
    }
    for client in [&mut one, &mut two] {
        client.listen(&host);
        let view = client.view();
        assert_eq!(*view, SessionView::new(host.read(session).unwrap()));
        let tabs: Vec<_> = view
            .tabs()
            .map(|tab| (tab.name.as_deref(), tab.locked))
            .collect();
        assert_eq!(tabs, [(Some("api"), false), (Some("web"), true)]);
        assert!(view.tabs().all(|tab| tab.blocks().count() == 2));
    }
}

/// A tab that nobody looks at waits for an undo. Until then it has in front
/// what everyone else has there, which can change.
#[test]
fn a_tab_whose_block_closes_out_of_sight_has_it_back_after_an_undo() {
    let (mut host, session, chosen) = Host::with_shell();
    let tab = host.tab(chosen);
    let mate = host.open(SHELL, with(chosen));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    let left = |client: &Client| {
        let screen = client.own.screen_in(client.view(), tab).unwrap();
        (screen.focus, screen.zoomed)
    };
    client.focus(chosen);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(other);
    host.does(Request::close(CloseTarget::Block(chosen), 5000));
    client.listen(&host);
    assert_eq!(left(&client), (mate, true));
    let new = host.open(SHELL, with(chosen));
    client.listen(&host);
    assert_eq!(left(&client), (new, true));
    assert_eq!(client.focused(), Some(other));
    host.does(Request::undo_close(None));
    client.listen(&host);
    assert_eq!(left(&client), (chosen, true));
}

#[test]
fn no_request_carries_a_layout_of_blocks_that_exist() {
    // Anything new in the constructors has to be added here.
    let (host, session, block) = Host::with_shell();
    let (tab, name) = (host.tab(block), Some("x".to_owned()));
    let operation = OperationId::from_bytes([1; 16]);
    let all = [
        Request::place(block, with(block)),
        Request::hide(block, session),
        Request::swap(block, block),
        Request::divider(block, block, phux_core::block::Share::HALF),
        Request::bring_forward(block),
        Request::rename_block(block, name.clone()),
        Request::rename_tab(tab, name),
        Request::lock_tab(tab, true),
        Request::move_tab(tab, session, 0),
        Request::rename_session(session, String::new()),
        Request::close(CloseTarget::Tab(tab), 0),
        Request::close_if_empty(CloseTarget::Tab(tab)),
        Request::kill(CloseTarget::Tab(tab)),
        Request::undo_close(None),
        Request::undo(operation),
    ];
    for request in all {
        assert!(!matches!(request.op(), Op::SessionArrange { .. }));
        let text = serde_json::to_string(request.op()).unwrap();
        assert!(!text.contains("layout") && !text.contains("leaf"), "{text}");
    }
    let close = |request: Request| match request.op().clone() {
        Op::Close {
            only_if_empty,
            force,
            ..
        } => (only_if_empty, force),
        other => panic!("{other:?}"),
    };
    let target = CloseTarget::Block(block);
    assert_eq!(close(Request::close(target, 0)), (false, false));
    assert_eq!(close(Request::close_if_empty(target)), (true, false));
    assert_eq!(close(Request::kill(target)), (false, true));
    let source = include_str!("../../src/blocks/request.rs");
    assert!(!source.contains("SessionArrange") && !source.contains("pub Op"));
}

const fn update(host: &Host, at: At, changes: Vec<Change>) -> Update {
    Update {
        server: host.server,
        at,
        changes,
    }
}

#[test]
fn a_gap_asks_for_a_read_and_keeps_what_is_shown() {
    let (mut host, session, shell) = Host::with_shell();
    let mut client = Client::new(&host, session);
    let before = client.view().clone();
    host.open(SHELL, at(shell, Side::Right));
    host.open(SHELL, at(shell, Side::Left));
    let sent = host.sent[&session].clone();
    let last = sent.last().unwrap().clone();
    assert_eq!(client.mirror.update(last.clone()), Heard::ReadAgain);
    assert!(!client.mirror.is_current());
    assert_eq!(*client.view(), before);
    // Until the read arrives everything is kept, not lost and not shown.
    let read = host.read(session).unwrap();
    host.does(Request::rename_block(shell, Some("late".to_owned())));
    let late = host.sent[&session].last().unwrap().clone();
    assert_eq!(client.mirror.update(late), Heard::Same);
    assert_eq!(*client.view(), before);
    assert_eq!(client.mirror.read(read), Heard::Changed);
    assert!(client.mirror.is_current());
    assert_eq!(
        *client.view(),
        SessionView::new(host.read(session).unwrap())
    );
    // What the read included already changes nothing.
    assert_eq!(client.mirror.update(last), Heard::Same);
}

#[test]
fn a_stale_read_never_overwrites_a_fresh_one() {
    let (mut host, session, shell) = Host::with_shell();
    let mut client = Client::new(&host, session);
    let stale = host.read(session).unwrap();
    host.open(SHELL, at(shell, Side::Right));
    client.listen(&host);
    let fresh = client.view().clone();
    assert_eq!(client.mirror.read(stale.clone()), Heard::Same);
    assert_eq!(*client.view(), fresh);
    assert_eq!(client.mirror.missed(), Heard::ReadAgain);
    assert_eq!(client.mirror.read(stale), Heard::ReadAgain);
    assert_eq!(*client.view(), fresh);
    // Only what is not stored is older.
    let _ = client.mirror.read(host.read(session).unwrap());
    let stale = host.read(session).unwrap();
    host.now(shell, |live| live.status = Some(crate::cards::says("new")));
    client.heard = host.sent[&session].len() - 1;
    client.listen(&host);
    assert_eq!(client.mirror.read(stale), Heard::Same);
    assert!(client.view().live_of(shell).unwrap().status.is_some());
}

#[test]
fn a_read_that_still_misses_something_is_followed_by_another() {
    let (mut host, session, shell) = Host::with_shell();
    let mut mirror: Mirror = Mirror::new();
    let early = host.read(session).unwrap();
    host.open(SHELL, at(shell, Side::Right));
    host.open(SHELL, at(shell, Side::Left));
    let last = host.sent[&session].last().unwrap().clone();
    assert_eq!(mirror.update(last), Heard::Same);
    assert_eq!(mirror.read(early), Heard::ReadAgain);
    assert!(mirror.view().is_some() && !mirror.is_current());
    assert_eq!(mirror.read(host.read(session).unwrap()), Heard::Changed);
}

#[test]
fn more_updates_than_are_kept_ask_for_another_read() {
    let (mut host, session, shell) = Host::with_shell();
    let early = host.read(session).unwrap();
    let mut mirror: Mirror = Mirror::new();
    for n in 0..1100 {
        host.does(Request::rename_block(shell, Some(n.to_string())));
        let last = host.sent[&session].last().unwrap().clone();
        assert_eq!(mirror.update(last), Heard::Same);
    }
    assert_eq!(mirror.read(early), Heard::ReadAgain);
    assert_eq!(mirror.read(host.read(session).unwrap()), Heard::Changed);
}

#[test]
fn a_new_server_process_counts_live_changes_from_the_start() {
    let (mut host, session, shell) = Host::with_shell();
    for title in ["a", "b", "c"] {
        host.now(shell, |live| live.status = Some(crate::cards::says(title)));
    }
    let mut client = Client::new(&host, session);
    host.restart();
    host.now(shell, |live| live.status = Some(crate::cards::says("d")));
    let first = host.sent[&session][0].clone();
    assert_eq!(client.mirror.update(first), Heard::ReadAgain);
    let heard = client.mirror.read(host.read(session).unwrap());
    assert_eq!(heard, Heard::Changed);
    assert_eq!(client.view().live(), 1);
}

#[test]
fn half_a_change_changes_nothing() {
    let (mut host, session, shell) = Host::with_shell();
    let moved = host.open(SHELL, at(shell, Side::Right));
    let other = host.open(SHELL, new_tab(session));
    let before = SessionView::new(host.read(session).unwrap());
    host.does(Request::place(moved, at(other, Side::Right)));
    let mut at_two = before;
    let first = host.sent[&session].last().unwrap().clone();
    assert_eq!(at_two.apply(first.clone()), Step::Done);
    assert_eq!(at_two.apply(first), Step::Old);
    host.does(Request::place(moved, new_tab(session)));
    let mut second = host.sent[&session].last().unwrap().clone();
    assert!(second.changes.len() >= 3, "{second:?}");
    // Each part alone would leave the block in two tabs or none, or a tab
    // that is not in the order.
    let changes = std::mem::take(&mut second.changes);
    for lost in 0..changes.len() {
        let mut part = second.clone();
        part.changes.clone_from(&changes);
        part.changes.remove(lost);
        let mut view = at_two.clone();
        assert_eq!(
            view.apply(part),
            Step::ReadAgain,
            "without {:?}",
            changes[lost]
        );
        assert_eq!(view, at_two);
    }
    // Nor does one that says two things about a block before it fails.
    let mut twice = second.clone();
    for name in ["a", "b"] {
        let mut named = at_two.block(moved).unwrap().clone();
        named.name = Some(name.to_owned());
        twice.changes.push(Change::Block(Box::new(named)));
    }
    twice.changes.push(Change::Unknown);
    let before = at_two.clone();
    assert_eq!(at_two.apply(twice), Step::ReadAgain);
    assert_eq!(at_two, before);
    second.changes = changes;
    assert_eq!(at_two.apply(second), Step::Done);
    assert_eq!(at_two, SessionView::new(host.read(session).unwrap()));
}

#[test]
fn an_unknown_change_asks_for_a_read_and_one_about_nothing_here_does_not() {
    let (host, session, shell) = Host::with_shell();
    let mut view = SessionView::new(host.read(session).unwrap());
    let before = view.clone();
    let next = view.view() + 1;
    let name = |n| Change::ClosingOver(OperationId::from_bytes([n; 16]));
    let unknown = update(&host, At::View(next), vec![name(1), Change::Unknown]);
    assert_eq!(view.apply(unknown), Step::ReadAgain);
    let stranger = phux_core::block::BlockKey::from_bytes([9; 16]);
    let about = update(&host, At::Live(1), vec![Change::Status(stranger, None)]);
    assert_eq!(view.apply(about), Step::ReadAgain);
    assert_eq!(view, before);
    assert_eq!(view.apply(update(&host, At::Live(1), vec![])), Step::Done);
    assert_eq!(view.live(), 1);
    let gone = update(&host, At::View(next), vec![Change::SessionGone]);
    assert_eq!(view.apply(gone.clone()), Step::Gone);
    assert!(view.block(shell).is_some());
    let mut mirror: Mirror = Mirror::new();
    let _ = mirror.read(host.read(session).unwrap());
    assert_eq!(mirror.update(gone), Heard::Gone);
    assert_eq!(
        mirror.update(update(&host, At::Live(1), vec![])),
        Heard::Gone
    );
}

#[test]
fn a_read_in_parts_is_the_same_read() {
    let (mut host, session, shell) = Host::with_shell();
    host.open(SHELL, at(shell, Side::Right));
    let whole = host.read(session).unwrap();
    let (mut first, mut rest) = (whole.clone(), whole.clone());
    first.blocks.truncate(1);
    rest.blocks.remove(0);
    (rest.tabs, rest.closes) = (Vec::new(), Vec::new());
    let mut torn = rest.clone();
    torn.live += 1;
    assert_eq!(first.join(torn), Err(Torn));
    first.join(rest).unwrap();
    assert_eq!(first, whole);
}

#[test]
fn a_direction_never_guesses() {
    let (mut host, session, left) = Host::with_shell();
    let upper = host.open(SHELL, at(left, Side::Right));
    let lower = host.open(SHELL, at(upper, Side::Below));
    let mut client = Client::new(&host, session);
    let beside = |client: &Client, block, side| client.view().beside(block, side).unwrap();
    assert_eq!(beside(&client, upper, Side::Left), Beside::One(left));
    assert_eq!(beside(&client, upper, Side::Below), Beside::One(lower));
    assert_eq!(beside(&client, lower, Side::Above), Beside::One(upper));
    assert_eq!(beside(&client, left, Side::Left), Beside::Nothing);
    let both = Beside::Several(vec![upper, lower]);
    assert_eq!(beside(&client, left, Side::Right), both);
    // What this client shows makes no difference.
    let hidden = host.open(SHELL, with(left));
    client.listen(&host);
    client.focus(hidden);
    let stack = Beside::Several(vec![left, hidden]);
    assert_eq!(beside(&client, upper, Side::Left), stack);
    assert_eq!(beside(&client, hidden, Side::Right), both);
    // What is closing is not there, for anyone.
    host.does(Request::close(CloseTarget::Block(lower), 5000));
    client.listen(&host);
    assert_eq!(beside(&client, left, Side::Right), Beside::One(upper));
    let closing = client.view().beside(lower, Side::Left);
    assert_eq!(closing, Err(NoPosition::Closing(lower)));
}

#[test]
fn an_agent_looks_around_from_the_terminal_it_runs_in() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let runs_in = NewBlock {
        runs_in: Some(here(left)),
        ..agent("runs-in")
    };
    let runs_in = host.open_block(runs_in, nowhere(session));
    let shown = phux_core::block::PlaceAt::Detached {
        session,
        why: Why::ShownWith { block: right },
    };
    let shown_with = host.open_block(agent("shown-with"), shown);
    let elsewhere = NewBlock {
        runs_in: Some(BlockRef {
            host: FAR,
            block: left,
        }),
        ..agent("far")
    };
    let elsewhere = host.open_block(elsewhere, nowhere(session));
    let view = SessionView::new(host.read(session).unwrap());
    assert_eq!(view.beside(runs_in, Side::Right), Ok(Beside::One(right)));
    assert_eq!(view.beside(shown_with, Side::Left), Ok(Beside::One(left)));
    let lost = view.beside(elsewhere, Side::Right);
    assert_eq!(lost, Err(NoPosition::NoPlace(elsewhere)));
    let stranger = phux_core::block::BlockKey::from_bytes([9; 16]);
    let nobody = view.beside(stranger, Side::Right);
    assert_eq!(nobody, Err(NoPosition::Unknown(stranger)));
}

#[test]
fn closing_a_tab_counts_what_is_hidden_in_it() {
    let (mut host, session, shell) = Host::with_shell();
    let hidden = host.open(SHELL, with(shell));
    let bound = NewBlock {
        bound_to: Some(hidden),
        ..new_block(SHELL)
    };
    let bound = host.open_block(bound, nowhere(session));
    let loose = host.open(SHELL, nowhere(session));
    let view = SessionView::new(host.read(session).unwrap());
    let sorted = |mut keys: Vec<_>| {
        keys.sort_unstable();
        keys
    };
    let tab = view.takes_along(CloseTarget::Tab(host.tab(shell))).ends;
    assert_eq!(sorted(tab), sorted(vec![shell, hidden, bound]));
    let block = view.takes_along(CloseTarget::Block(hidden)).ends;
    assert_eq!(sorted(block), sorted(vec![hidden, bound]));
    let all = view.takes_along(CloseTarget::Session(session));
    assert_eq!(all.stays, []);
    assert_eq!(sorted(all.ends), sorted(vec![shell, hidden, bound, loose]));
    // One that only is shown here goes on where it lives, unless it is what
    // a person closes.
    let mut read = host.read(session).unwrap();
    let row = read.blocks.iter_mut().find(|row| row.block.key == hidden);
    let row = &mut row.unwrap().block;
    (row.home, row.borrowed) = (phux_core::block::Home::On(FAR), true);
    let view = SessionView::new(read);
    let tab = view.takes_along(CloseTarget::Tab(host.tab(shell)));
    assert_eq!(
        (sorted(tab.ends), tab.stays),
        (sorted(vec![shell, bound]), vec![hidden])
    );
    let block = view.takes_along(CloseTarget::Block(hidden));
    assert_eq!(
        (sorted(block.ends), block.stays),
        (sorted(vec![hidden, bound]), vec![])
    );
}

#[test]
fn a_closing_tab_is_not_drawn_and_an_undo_brings_it_back_whole() {
    let (mut host, session, shell) = Host::with_shell();
    let hidden = host.open(SHELL, with(shell));
    let bound = NewBlock {
        bound_to: Some(hidden),
        ..new_block(SHELL)
    };
    let bound = host.open_block(bound, nowhere(session));
    let mut client = Client::new(&host, session);
    let before = (client.own.clone(), client.screen());
    let tab = host.tab(shell);
    let reply = host.does(Request::close(CloseTarget::Tab(tab), 5000));
    client.listen(&host);
    let view = client.view();
    assert_eq!(view.drawn(tab), None);
    assert!(view.tab(tab).is_some());
    assert_eq!(rows(view), []);
    let close = reply.closing.unwrap();
    for block in [shell, hidden, bound] {
        assert_eq!(view.closing(block).unwrap().close, close.close);
    }
    host.does(Request::undo_close(None));
    client.listen(&host);
    assert_eq!(client.screen(), before.1);
}

#[test]
fn a_name_nobody_gave_is_missing() {
    let (host, session, shell) = Host::with_shell();
    let view = SessionView::new(host.read(session).unwrap());
    assert_eq!(view.tab(host.tab(shell)).unwrap().name, None);
    assert_eq!(view.block(shell).unwrap().name, None);
}

#[test]
fn a_block_that_comes_from_another_session_brings_its_questions() {
    let (mut host, session, _) = Host::with_shell();
    let elsewhere = host.session("elsewhere");
    let helper = host.open_block(agent("helper"), nowhere(elsewhere));
    host.now(helper, |live| live.asks.push(crate::cards::ask("deploy?")));
    let mut client = Client::new(&host, session);
    host.does(Request::place(helper, new_tab(session)));
    client.listen(&host);
    assert_eq!(client.view().live_of(helper).unwrap().asks.len(), 1);
    assert_eq!(
        *client.view(),
        SessionView::new(host.read(session).unwrap())
    );
}

#[test]
fn a_broken_read_is_shown_and_not_refused() {
    let (mut host, session, shell) = Host::with_shell();
    let hidden = host.open(SHELL, at(shell, Side::Right));
    let mut read = host.read(session).unwrap();
    // One record this client may not see, and one that is nowhere.
    read.blocks.retain(|row| row.block.key != hidden);
    let mut lost = read.blocks[0].clone();
    let mut older = lost.clone();
    older.block.key = phux_core::block::BlockKey::from_bytes([10; 16]);
    older.block.alias = phux_core::block::Alias(0);
    read.blocks.push(older.clone());
    lost.block.key = phux_core::block::BlockKey::from_bytes([9; 16]);
    read.blocks.push(lost.clone());
    let view = SessionView::new(read);
    let listed: Vec<_> = rows(&view).into_iter().map(|row| row.block).collect();
    let numbered = [older.block.key, lost.block.key];
    assert_eq!(listed, [&[shell, hidden][..], &numbered].concat());
    let mut own = Own::new(Some(1));
    assert!(own.focus(&view, hidden));
    assert_eq!(own.screen(&view).unwrap().drawn(), [shell, hidden]);
}

#[test]
fn a_session_that_is_not_there_any_more_is_gone() {
    let (mut host, session, _) = Host::with_shell();
    let mut client = Client::new(&host, session);
    assert_eq!(client.mirror.missed(), Heard::ReadAgain);
    assert_eq!(client.mirror.gone(), Heard::Gone);
    assert!(client.mirror.is_gone() && !client.mirror.is_current());
    // Its last picture is still there, and nothing brings it back.
    assert!(client.mirror.view().is_some());
    assert_eq!(client.mirror.read(host.read(session).unwrap()), Heard::Gone);
    host.does(Request::rename_session(session, "x".to_owned()));
    let late = host.sent[&session].last().unwrap().clone();
    assert_eq!(client.mirror.update(late), Heard::Gone);
    assert_eq!(client.mirror.missed(), Heard::Gone);
}
