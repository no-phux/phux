//! Blocks drawn in another's spot or over the tab, and what was used before.

use phux_client_core::blocks::{Request, Then, rows};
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
fn a_conversation_that_gets_its_own_spot_leaves_its_terminal_in_front() {
    let (mut host, session, terminal) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let talk = host.open_block(agent("talk"), shown_with(session, terminal));
    let mut client = Client::new(&host, session);
    client.focus(talk);
    client.focus(other);
    // Someone puts another in front of the terminal, in a tab not on screen.
    let mate = host.open(SHELL, with(terminal));
    host.does(Request::bring_forward(mate));
    client.listen(&host);
    let view = client.mirror.view().unwrap();
    assert!(client.own.show_tab(view, host.tab(terminal)));
    assert_eq!(client.screen().drawn(), [talk]);
    host.does(Request::place(talk, at(terminal, Side::Right)));
    client.listen(&host);
    assert_eq!(client.screen().drawn(), [terminal, talk]);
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

fn popup(session: phux_core::SessionKey, client: &str) -> PlaceAt {
    PlaceAt::Detached {
        session,
        why: Why::Popup {
            client: client.to_owned(),
        },
    }
}

#[test]
fn a_popup_of_this_client_is_there_for_as_long_as_it_exists() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(right);
    let ours = host.open(SHELL, popup(session, "1"));
    let theirs = host.open(SHELL, popup(session, "22"));
    client.listen(&host);
    // Nobody has to ask for it, and another's is not shown here.
    let screen = client.screen();
    assert_eq!((screen.floating.clone(), screen.focus), (vec![ours], ours));
    assert_eq!(screen.drawn(), [left, right, ours]);
    assert_eq!(client.focused(), Some(ours));
    // Whatever is called up goes under it.
    client.focus(left);
    assert_eq!(client.focused(), Some(ours));
    let view = client.mirror.view().unwrap();
    assert!(client.own.show_tab(view, host.tab(other)));
    let view = client.mirror.view().unwrap();
    client.own.focus_when_here(view, right);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.focus), (Some(host.tab(right)), ours));
    assert_eq!(client.own.look(client.view(), Side::Left), None);
    let view = client.mirror.view().unwrap();
    assert!(!client.own.zoom(view, true));
    // Any tab for itself has nothing over it.
    let tab = client.own.screen_in(client.view(), host.tab(left)).unwrap();
    assert_eq!((tab.floating, tab.focus), (vec![], right));
    // Lists say whose it is.
    let marked: Vec<_> = rows(client.view())
        .iter()
        .filter_map(|row| Some((row.block, row.popup_of?)))
        .collect();
    assert_eq!(marked, [(ours, 1), (theirs, 22)]);
    // It goes when that is asked for, and what is under it is there.
    host.does(Request::hide(ours, session));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.floating, screen.focus), (vec![], right));
    host.does(Request::place(ours, popup(session, "1")));
    client.listen(&host);
    assert_eq!(client.focused(), Some(ours));
    host.does(Request::close(CloseTarget::Block(ours), 5000));
    client.listen(&host);
    assert_eq!(client.focused(), Some(right));
    host.does(Request::undo_close(None));
    client.listen(&host);
    assert_eq!(client.focused(), Some(ours));
}

#[test]
fn a_popup_asked_for_comes_up_though_the_person_went_elsewhere() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    let open = Request::open(&crate::host::shell(), popup(session, "1"), None);
    let operation = host.app_asks(&open);
    client.own.asked(operation, Then::Focus);
    client.focus(right);
    client.listen(&host);
    let outcome = host.outcomes[0].clone();
    client.own.answered(client.mirror.view().unwrap(), &outcome);
    let made = outcome.result.unwrap().blocks[0].block;
    let screen = client.screen();
    assert_eq!((screen.floating, screen.focus), (vec![made], made));
}

#[test]
fn the_newest_popup_is_on_top_until_another_is_raised() {
    let (mut host, session, shell) = Host::with_shell();
    let first = host.open(SHELL, popup(session, "1"));
    let second = host.open(SHELL, popup(session, "1"));
    let third = host.open(SHELL, popup(session, "1"));
    let mut client = Client::new(&host, session);
    assert_eq!(client.screen().floating, [first, second, third]);
    client.focus(first);
    assert_eq!(client.screen().floating, [second, third, first]);
    assert_eq!(client.focused(), Some(first));
    // With no tab under them, one is all there is, and the rest is over it.
    host.does(Request::close(CloseTarget::Block(shell), 0));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!(screen.tab, None);
    assert_eq!(screen.drawn().len(), 3);
    assert!(screen.drawn().contains(&screen.focus));
    assert_eq!(screen.focus, first);
}

#[test]
fn a_block_shown_by_itself_that_becomes_a_popup_is_drawn_once() {
    let (mut host, session, shell) = Host::with_shell();
    let loose = host.open(SHELL, nowhere(session));
    let mut client = Client::new(&host, session);
    client.focus(loose);
    assert_eq!(client.screen().drawn(), [loose]);
    host.does(Request::place(loose, popup(session, "1")));
    client.listen(&host);
    assert_eq!(client.screen().drawn(), [shell, loose]);
    assert_eq!(client.focused(), Some(loose));
    // The oldest is the one with the lowest number, whatever its key.
    let second = host.open(SHELL, popup(session, "1"));
    let mut read = host.read(session).unwrap();
    let row = read.blocks.iter_mut().find(|row| row.block.key == second);
    row.unwrap().block.alias = phux_core::block::Alias(0);
    let view = phux_client_core::blocks::SessionView::new(read);
    assert_eq!(view.popups_of(1), [second, loose]);
}

#[test]
fn a_popup_that_gets_a_spot_keeps_the_keyboard() {
    let (mut host, session, _) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let ours = host.open(SHELL, popup(session, "1"));
    let mut client = Client::new(&host, session);
    host.does(Request::place(ours, at(other, Side::Right)));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.focus), (Some(host.tab(other)), ours));
}

#[test]
fn a_client_with_a_new_number_has_new_popups() {
    let (mut host, session, shell) = Host::with_shell();
    let old = host.open(SHELL, popup(session, "1"));
    let new = host.open(SHELL, popup(session, "7"));
    let mut client = Client::new(&host, session);
    assert_eq!(client.focused(), Some(old));
    client.own.set_client(Some(7));
    client.settle();
    assert_eq!(client.focused(), Some(new));
    client.own.set_client(None);
    client.settle();
    assert_eq!(client.focused(), Some(shell));
}

#[test]
fn what_a_client_shows_is_told_with_everything_that_is_drawn() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    host.open(SHELL, with(right));
    let mut client = Client::new(&host, session);
    let showing = |client: &Client, seen| client.own.showing(client.view(), seen);
    let tab = Some(host.tab(left));
    let first = showing(&client, true);
    assert_eq!(
        (first.session, first.tab, first.block),
        (session, tab, Some(left))
    );
    assert_eq!((first.visible, first.zoomed), (vec![left, right], false));
    client.own.zoom(client.mirror.view().unwrap(), true);
    let zoomed = showing(&client, true);
    assert_eq!((zoomed.visible, zoomed.zoomed), (vec![left], true));
    let ours = host.open(SHELL, popup(session, "1"));
    client.listen(&host);
    let over = showing(&client, true);
    assert_eq!((over.block, over.visible), (Some(ours), vec![left, ours]));
    // In the background nobody sees any of it.
    let away = showing(&client, false);
    assert_eq!((away.tab, away.visible), (tab, vec![]));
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
fn the_last_tab_is_the_one_used_before() {
    let (mut host, session, one) = Host::with_shell();
    let beside = host.open(SHELL, at(one, Side::Right));
    let two = host.open(SHELL, new_tab(session));
    let three = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    let last = |client: &Client| client.own.last_tab(client.view());
    assert_eq!(last(&client), None);
    client.focus(three);
    client.focus(one);
    client.focus(beside);
    assert_eq!(last(&client), Some(host.tab(three)));
    client.focus(two);
    assert_eq!(last(&client), Some(host.tab(one)));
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
    assert_eq!(last(&client), Some(host.tab(one)));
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
    client
        .own
        .set_divider(client.mirror.view().unwrap(), upper, lower, small);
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
