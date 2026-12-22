//! Blocks drawn in another's spot or over the tab, and what was used before.

use phux_client_core::blocks::Request;
use phux_core::block::{CloseTarget, PlaceAt, Share, Side, Why};

use crate::cards::says;
use crate::host::{Client, Host, SHELL, agent, at, new_tab, nowhere, with};

const fn shown_with(session: phux_core::SessionKey, block: phux_core::block::BlockKey) -> PlaceAt {
    PlaceAt::Detached {
        session,
        why: Why::ShownWith { block },
    }
}

#[test]
fn a_conversation_is_drawn_in_its_terminals_spot() {
    let (mut host, session, terminal) = Host::with_shell();
    let neighbor = host.open(SHELL, at(terminal, Side::Right));
    let talk = host.open_block(agent("talk"), shown_with(session, terminal));
    let (mut one, two) = (Client::new(&host, session), Client::new(&host, session));
    let spots = |client: &Client| client.screen().layout.leaves()[0].clone();
    assert_eq!(
        (spots(&one).drawn, spots(&one).guests),
        (terminal, vec![talk])
    );
    one.focus(talk);
    let screen = one.screen();
    assert_eq!(screen.tab, Some(host.tab(terminal)));
    assert_eq!((screen.focus, screen.drawn()), (talk, vec![talk, neighbor]));
    assert_eq!(spots(&one).member, terminal);
    // Only here.
    assert_eq!(two.screen().drawn(), [terminal, neighbor]);
    // It stays drawn there, and the keyboard comes back to it.
    one.focus(neighbor);
    assert_eq!(one.screen().drawn(), [talk, neighbor]);
    assert_eq!(one.own.look(one.view(), Side::Left), Some(talk));
    let title = one.own.tab_title(one.view(), host.tab(terminal));
    assert_eq!(title, "plain");
    one.focus(terminal);
    assert_eq!(one.screen().drawn(), [terminal, neighbor]);
    // Zoomed, switching between the two keeps the zoom.
    one.own.zoom(one.mirror.view().unwrap(), true);
    one.focus(talk);
    let screen = one.screen();
    assert_eq!((screen.drawn(), screen.zoomed), (vec![talk], true));
    // Given a spot and put back, it has to be chosen again.
    one.focus(neighbor);
    host.does(Request::place(talk, new_tab(session)));
    host.does(Request::place(talk, shown_with(session, terminal)));
    one.listen(&host);
    assert_eq!(one.screen().drawn(), [terminal, neighbor]);
    one.focus(talk);
    one.own.zoom(one.mirror.view().unwrap(), true);
    // When it goes, its terminal is there again.
    host.does(Request::close(CloseTarget::Block(talk), 5000));
    one.listen(&host);
    let screen = one.screen();
    assert_eq!((screen.focus, screen.zoomed), (terminal, true));
    assert_eq!(spots(&one).guests, []);
}

#[test]
fn the_keyboard_goes_with_a_conversation_that_gets_its_own_spot() {
    let (mut host, session, terminal) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let talk = host.open_block(agent("talk"), shown_with(session, terminal));
    let mut client = Client::new(&host, session);
    client.focus(talk);
    client.own.zoom(client.mirror.view().unwrap(), true);
    host.does(Request::place(talk, at(other, Side::Below)));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.focus), (Some(host.tab(other)), talk));
    assert!(screen.zoomed);
    let left = client
        .own
        .screen_in(client.view(), host.tab(terminal))
        .unwrap();
    assert_eq!((left.focus, left.zoomed), (terminal, false));
    // And back into it.
    host.does(Request::place(talk, shown_with(session, terminal)));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.focus), (Some(host.tab(terminal)), talk));
}

#[test]
fn a_block_that_was_shown_by_itself_leaves_the_zoom_under_it() {
    let (mut host, session, left) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let helper = host.open_block(agent("helper"), nowhere(session));
    let orphan = host.open_block(agent("orphan"), shown_with(session, helper));
    let mut client = Client::new(&host, session);
    // What it is shown with is nowhere, so it can't be drawn in it.
    assert_eq!(client.view().drawn_in(orphan), None);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(helper);
    host.does(Request::place(helper, at(other, Side::Right)));
    client.listen(&host);
    assert_eq!(client.focused(), Some(helper));
    assert!(!client.screen().zoomed);
    let under = client.own.screen_in(client.view(), host.tab(left)).unwrap();
    assert!(under.zoomed);
}

#[test]
fn a_popup_floats_over_the_tab() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    client.focus(right);
    let popup = |client: &str| PlaceAt::Detached {
        session,
        why: Why::Popup {
            client: client.to_owned(),
        },
    };
    let ours = host.open(SHELL, popup("1"));
    let theirs = host.open(SHELL, popup("22"));
    client.listen(&host);
    // It is over nothing until this client says so.
    assert_eq!(client.screen().floating, None);
    assert_eq!(client.view().popup_of(ours), Some(1));
    assert_eq!(client.view().popup_of(theirs), Some(22));
    assert_eq!(client.view().popup_of(left), None);
    client.focus(ours);
    let screen = client.screen();
    assert_eq!((screen.floating, screen.focus), (Some(ours), ours));
    assert_eq!(screen.tab, Some(host.tab(left)));
    assert_eq!(screen.drawn(), [left, right, ours]);
    assert_eq!(client.focused(), Some(ours));
    // Any tab for itself has nothing over it.
    let tab = client.own.screen_in(client.view(), host.tab(left)).unwrap();
    assert_eq!((tab.floating, tab.focus), (None, right));
    // Taken off screen, it does not come back as a whole screen of its own.
    host.does(Request::hide(ours, session));
    client.listen(&host);
    assert_eq!(client.screen().focus, right);
    host.does(Request::place(ours, popup("1")));
    client.listen(&host);
    client.focus(ours);
    host.does(Request::close(CloseTarget::Block(ours), 0));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.floating, screen.focus), (None, right));
    // With no tab under it, it is all there is.
    for block in [left, right] {
        host.does(Request::close(CloseTarget::Block(block), 0));
    }
    client.listen(&host);
    client.focus(theirs);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.drawn()), (None, vec![theirs]));
}

#[test]
fn any_tab_can_be_drawn_without_going_there() {
    let (mut host, session, first) = Host::with_shell();
    let left = host.open(SHELL, new_tab(session));
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    client.focus(right);
    client.focus(first);
    let before = client.own.clone();
    let tab = client.own.screen_in(client.view(), host.tab(left)).unwrap();
    assert_eq!((tab.focus, tab.drawn()), (right, vec![left, right]));
    assert_eq!(client.own, before);
    host.does(Request::close(CloseTarget::Tab(host.tab(left)), 5000));
    client.listen(&host);
    assert_eq!(client.own.screen_in(client.view(), host.tab(left)), None);
}

#[test]
fn the_last_tab_and_block_are_the_ones_used_before() {
    let (mut host, session, one) = Host::with_shell();
    let beside = host.open(SHELL, at(one, Side::Right));
    let two = host.open(SHELL, new_tab(session));
    let three = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    let last = |client: &Client| {
        let view = client.view();
        (client.own.last_tab(view), client.own.last_block(view))
    };
    assert_eq!(last(&client), (None, None));
    client.focus(three);
    client.focus(one);
    client.focus(beside);
    assert_eq!(last(&client), (Some(host.tab(three)), Some(one)));
    client.focus(two);
    assert_eq!(last(&client), (Some(host.tab(one)), Some(beside)));
    host.does(Request::close(CloseTarget::Tab(host.tab(one)), 5000));
    client.listen(&host);
    assert_eq!(client.own.last_tab(client.view()), Some(host.tab(three)));
    host.does(Request::undo_close(None));
    client.listen(&host);
    // Going back and forth forgets nobody.
    for _ in 0..200 {
        client.focus(one);
        client.focus(two);
    }
    let view = client.view();
    host.does(Request::close(CloseTarget::Tab(host.tab(one)), 5000));
    assert_eq!(client.own.last_tab(view), Some(host.tab(one)));
    client.listen(&host);
    assert_eq!(client.own.last_tab(client.view()), Some(host.tab(three)));
    host.does(Request::undo_close(None));
    client.focus(two);
    client.listen(&host);
    client.focus(beside);
    client.focus(two);
    // What is gone was not the last one any more.
    host.does(Request::close(CloseTarget::Block(beside), 5000));
    client.listen(&host);
    assert_eq!(last(&client), (Some(host.tab(one)), Some(one)));
    // A tab that closes gives way to the last one used, not to its neighbor.
    host.does(Request::close(CloseTarget::Tab(host.tab(two)), 0));
    client.listen(&host);
    assert_eq!(client.focused(), Some(one));
}

#[test]
fn switching_inside_a_zoomed_stack_keeps_the_zoom() {
    let (mut host, session, shell) = Host::with_shell();
    let front = host.open(SHELL, at(shell, Side::Right));
    let behind = host.open(SHELL, with(front));
    let mut client = Client::new(&host, session);
    client.focus(front);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(behind);
    let screen = client.screen();
    assert_eq!((screen.drawn(), screen.zoomed), (vec![behind], true));
    client.focus(shell);
    assert!(!client.screen().zoomed);
}

#[test]
fn a_zoomed_stack_nobody_looks_at_stays_zoomed_when_its_front_goes() {
    let (mut host, session, shell) = Host::with_shell();
    let front = host.open(SHELL, at(shell, Side::Right));
    let behind = host.open(SHELL, with(front));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(front);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(other);
    let reply = host.does(Request::close(CloseTarget::Block(front), 5000));
    client.listen(&host);
    host.now += 10_000;
    let close = reply.closing.unwrap().close;
    assert!(host.report(phux_core::block::Op::CloseExpired { close }));
    client.listen(&host);
    let tab = client
        .own
        .screen_in(client.view(), host.tab(shell))
        .unwrap();
    assert_eq!((tab.focus, tab.zoomed), (behind, true));
}

#[test]
fn the_keyboard_looks_at_the_dividers_this_client_draws() {
    let (mut host, session, left) = Host::with_shell();
    let upper = host.open(SHELL, at(left, Side::Right));
    let lower = host.open(SHELL, at(upper, Side::Below));
    let mut client = Client::new(&host, session);
    let look = |client: &Client| client.own.look(client.view(), Side::Right);
    assert_eq!(look(&client), Some(upper));
    let small = Share::new(1000).unwrap();
    client.own.set_divider(upper, lower, small);
    assert_eq!(look(&client), Some(lower));
}

#[test]
fn a_tab_without_a_name_is_called_after_its_block() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let tab = host.tab(left);
    host.now(left, |live| live.status = Some(says("vim")));
    host.now(right, |live| live.status = Some(says("top")));
    let mut client = Client::new(&host, session);
    let title = |client: &Client| client.own.tab_title(client.view(), tab);
    assert_eq!(title(&client), "vim");
    client.focus(right);
    assert_eq!(title(&client), "top");
    host.does(Request::rename_tab(tab, Some("2024".to_owned())));
    client.listen(&host);
    assert_eq!(title(&client), "2024");
    // An old tab may have a name nobody can see.
    let mut read = host.read(session).unwrap();
    read.tabs[0].name = Some(" ".to_owned());
    let old = phux_client_core::blocks::SessionView::new(read);
    assert_eq!(client.own.tab_title(&old, tab), "top");
    // One that is closing still has something to say in "Closed vim".
    host.does(Request::rename_tab(tab, None));
    host.does(Request::close(CloseTarget::Tab(tab), 5000));
    client.listen(&host);
    assert_eq!(title(&client), "vim");
    let nobody = phux_core::block::TabKey::from_bytes([9; 16]);
    assert_eq!(client.own.tab_title(client.view(), nobody), "");
}
