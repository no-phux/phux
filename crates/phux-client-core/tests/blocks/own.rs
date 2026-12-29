//! What a client keeps for itself, one case at a time.

use phux_client_core::blocks::{Request, Then};
use phux_core::block::{CloseTarget, LayoutNode, Share, Side};

use crate::host::{Client, Host, SHELL, agent, at, new_tab, nowhere, with};

#[test]
fn focus_and_zoom_are_nobody_elses() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let (mut one, two) = (Client::new(&host, session), Client::new(&host, session));
    let before = host.model.clone();
    one.focus(right);
    assert!(one.own.zoom(one.mirror.view().unwrap(), true));
    assert_eq!(one.screen().drawn(), [right]);
    assert_eq!(two.focused(), Some(left));
    assert_eq!(two.screen().drawn(), [left, right]);
    assert_eq!(host.model, before);
}

#[test]
fn moving_the_keyboard_from_a_zoomed_block_shows_the_other() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    client.own.zoom(client.mirror.view().unwrap(), true);
    let to = client.own.look(client.view(), Side::Right).unwrap();
    client.focus(to);
    let screen = client.screen();
    assert_eq!((screen.focus, screen.zoomed), (right, false));
    assert_eq!(screen.drawn(), [left, right]);
}

#[test]
fn each_tab_keeps_its_own_zoom_and_keyboard() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(right);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(other);
    assert!(!client.screen().zoomed);
    assert!(
        client
            .own
            .show_tab(client.mirror.view().unwrap(), host.tab(left))
    );
    let screen = client.screen();
    assert_eq!((screen.focus, screen.zoomed), (right, true));
}

#[test]
fn the_keyboard_goes_with_its_block_to_another_tab() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let behind = host.open(SHELL, with(right));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(right);
    client.own.zoom(client.mirror.view().unwrap(), true);
    host.does(Request::place(right, at(other, Side::Above)));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!(screen.tab, Some(host.tab(other)));
    assert_eq!((screen.focus, screen.zoomed), (right, true));
    // The tab it left is as anyone would expect to find it.
    let left_behind = client.own.screen_in(client.view(), host.tab(left)).unwrap();
    assert_eq!((left_behind.focus, left_behind.zoomed), (behind, false));
}

#[test]
fn a_block_that_leaves_gives_the_keyboard_to_what_was_behind_it() {
    let (mut host, session, shell) = Host::with_shell();
    let last = host.open(SHELL, at(shell, Side::Right));
    let front = host.open(SHELL, at(last, Side::Right));
    let behind = host.open(SHELL, with(front));
    let mut client = Client::new(&host, session);
    client.focus(last);
    client.focus(front);
    client.own.zoom(client.mirror.view().unwrap(), true);
    host.does(Request::close(CloseTarget::Block(front), 0));
    client.listen(&host);
    // Not to `last`, which had it before, and the spot stays zoomed.
    let screen = client.screen();
    assert_eq!((screen.focus, screen.zoomed), (behind, true));
    host.does(Request::hide(behind, session));
    client.listen(&host);
    let screen = client.screen();
    assert_eq!((screen.focus, screen.zoomed), (last, false));
}

#[test]
fn a_chosen_front_stays_whatever_others_do() {
    let (mut host, session, shell) = Host::with_shell();
    let front = host.open(SHELL, at(shell, Side::Right));
    let behind = host.open(SHELL, with(front));
    let mut client = Client::new(&host, session);
    client.focus(behind);
    client.focus(shell);
    assert_eq!(client.screen().drawn(), [shell, behind]);
    // Others change the default, the stack's place and its company.
    let third = host.open(SHELL, with(front));
    let other = host.open(SHELL, at(shell, Side::Above));
    host.does(Request::bring_forward(third));
    host.does(Request::swap(other, front));
    host.does(Request::close(CloseTarget::Block(other), 0));
    client.listen(&host);
    assert_eq!(client.screen().drawn(), [front, shell, behind]);
}

#[test]
fn the_block_chosen_last_is_in_front_and_then_the_one_before_it() {
    let (mut host, session, shell) = Host::with_shell();
    let first = host.open(SHELL, at(shell, Side::Right));
    let second = host.open(SHELL, with(first));
    let third = host.open(SHELL, with(second));
    let mut client = Client::new(&host, session);
    for block in [third, second, shell] {
        client.focus(block);
    }
    assert_eq!(client.screen().drawn(), [shell, second]);
    host.does(Request::close(CloseTarget::Block(second), 0));
    client.listen(&host);
    assert_eq!(client.screen().drawn(), [shell, third]);
}

#[test]
fn a_block_put_behind_another_does_not_come_out_in_front() {
    let (mut host, session, shell) = Host::with_shell();
    let front = host.open(SHELL, at(shell, Side::Right));
    let behind = host.open(SHELL, with(front));
    let third = host.open(SHELL, at(shell, Side::Left));
    let mut client = Client::new(&host, session);
    client.focus(behind);
    client.focus(third);
    // Chosen over `front`, and now moved in with `shell`.
    host.does(Request::place(behind, with(shell)));
    let unsettled = client.own.clone();
    client.listen(&host);
    assert_eq!(unsettled.screen(client.view()), Some(client.screen()));
    assert_eq!(client.screen().drawn(), [third, shell, front]);
    // The block with the keyboard is never covered.
    host.does(Request::place(third, with(front)));
    client.listen(&host);
    assert_eq!(client.screen().drawn(), [shell, third]);
    client.focus(shell);
    assert_eq!(client.screen().drawn(), [shell, third]);
}

#[test]
fn a_tab_that_goes_leaves_the_last_one_used_on_screen() {
    let (mut host, session, first) = Host::with_shell();
    let second = host.open(SHELL, new_tab(session));
    let third = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(first);
    client.focus(second);
    let closed = host.does(Request::close(CloseTarget::Tab(host.tab(second)), 5000));
    client.listen(&host);
    assert_eq!(client.focused(), Some(first));
    host.does(Request::undo_close(Some(closed.closing.unwrap().close)));
    client.listen(&host);
    assert_eq!(client.focused(), Some(first));
    // Nobody used one before: its neighbor.
    let mut fresh = Client::new(&host, session);
    host.does(Request::close(CloseTarget::Block(first), 5000));
    fresh.listen(&host);
    assert_eq!(fresh.focused(), Some(second));
    host.does(Request::undo_close(None));
    client.listen(&host);
    for gone in [second, third] {
        host.does(Request::close(CloseTarget::Block(gone), 0));
    }
    client.listen(&host);
    assert_eq!(client.focused(), Some(first));
    host.does(Request::close(CloseTarget::Block(first), 0));
    client.listen(&host);
    assert_eq!(client.focused(), None);
    assert_eq!(client.own.screen(client.view()), None);
}

#[test]
fn a_block_in_no_tab_can_be_shown_and_followed_into_one() {
    let (mut host, session, shell) = Host::with_shell();
    let helper = host.open_block(agent("helper"), nowhere(session));
    let mut client = Client::new(&host, session);
    client.focus(helper);
    let screen = client.screen();
    assert_eq!((screen.tab, screen.drawn()), (None, vec![helper]));
    assert!(!client.own.zoom(client.mirror.view().unwrap(), true));
    assert_eq!(client.own.look(client.view(), Side::Left), None);
    host.does(Request::place(helper, at(shell, Side::Below)));
    client.listen(&host);
    assert_eq!(client.focused(), Some(helper));
    assert_eq!(client.screen().drawn(), [shell, helper]);
    // Taken off screen, it does not pop back up.
    host.does(Request::hide(helper, session));
    client.listen(&host);
    assert_eq!(client.focused(), Some(shell));
}

#[test]
fn what_is_under_a_block_shown_by_itself_stays_as_it_was() {
    let (mut host, session, shell) = Host::with_shell();
    let under = host.open(SHELL, at(shell, Side::Right));
    let other = host.open(SHELL, new_tab(session));
    let helper = host.open_block(agent("helper"), nowhere(session));
    let mut client = Client::new(&host, session);
    client.focus(under);
    client.focus(helper);
    host.does(Request::place(under, with(other)));
    client.listen(&host);
    host.does(Request::close(CloseTarget::Block(helper), 0));
    client.listen(&host);
    assert_eq!(client.focused(), Some(shell));
}

#[test]
fn the_keyboard_moves_to_the_longest_shared_edge() {
    let (mut host, session, left) = Host::with_shell();
    let upper = host.open(SHELL, at(left, Side::Right));
    let lower = host.open(SHELL, at(upper, Side::Below));
    host.does(Request::divider(upper, lower, Share::new(3000).unwrap()));
    let hidden = host.open(SHELL, with(lower));
    let mut client = Client::new(&host, session);
    let look = |client: &Client, side| client.own.look(client.view(), side);
    assert_eq!(look(&client, Side::Right), Some(lower));
    // What this client shows there, not what the server puts in front.
    client.focus(hidden);
    assert_eq!(look(&client, Side::Above), Some(upper));
    client.focus(left);
    assert_eq!(look(&client, Side::Right), Some(hidden));
    assert_eq!(look(&client, Side::Left), None);
    // Of equal ones, the first.
    host.does(Request::divider(upper, lower, Share::HALF));
    client.listen(&host);
    assert_eq!(look(&client, Side::Right), Some(upper));
}

fn shares(node: &LayoutNode<phux_client_core::blocks::Spot>, out: &mut Vec<u16>) {
    if let LayoutNode::Split(split) = node {
        out.push(split.share.get());
        shares(&split.first, out);
        shares(&split.second, out);
    }
}

/// A server that shares no dividers never hears of it, so it has to last.
#[test]
fn a_divider_of_this_client_outlives_the_blocks_it_was_named_by() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let lower = host.open(SHELL, at(right, Side::Below));
    let mut client = Client::new(&host, session);
    let drawn = |client: &Client| {
        let mut out = Vec::new();
        shares(&client.screen().layout, &mut out);
        out
    };
    let part = Share::new(7000).unwrap();
    let view = client.mirror.view().unwrap();
    client.own.set_divider(view, left, right, part);
    assert_eq!(drawn(&client), [7000, 5000]);
    host.does(Request::close(CloseTarget::Block(right), 0));
    client.listen(&host);
    assert_eq!(drawn(&client), [7000]);
    // What comes later on that side stands for it too.
    let last = host.open(SHELL, at(lower, Side::Below));
    client.listen(&host);
    host.does(Request::close(CloseTarget::Block(lower), 0));
    client.listen(&host);
    assert_eq!(drawn(&client), [7000]);
    host.does(Request::close(CloseTarget::Block(last), 0));
    host.open(SHELL, at(left, Side::Right));
    client.listen(&host);
    assert_eq!(drawn(&client), [5000], "that divider is gone");
}

#[test]
fn a_dragged_divider_moves_here_until_the_server_says_so() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    let drawn = |client: &Client| {
        let mut out = Vec::new();
        shares(&client.screen().layout, &mut out);
        out
    };
    let part = Share::new(7000).unwrap();
    let before = host.model.clone();
    for step in 1..=20 {
        let step = Share::new(5000 + 100 * step).unwrap();
        client
            .own
            .set_divider(client.mirror.view().unwrap(), right, left, step);
        assert_eq!(drawn(&client), [step.get()]);
    }
    assert_eq!(host.model, before);
    // Something else changing does not end the drag.
    host.does(Request::rename_block(left, Some("log".to_owned())));
    client.listen(&host);
    assert_eq!(drawn(&client), [7000]);
    host.does(Request::divider(left, right, part));
    client.listen(&host);
    assert_eq!(drawn(&client), [7000]);
    // It is the layout's now, so another client may move it.
    host.does(Request::divider(left, right, Share::HALF));
    client.listen(&host);
    assert_eq!(drawn(&client), [5000]);
    // Refused: back to where it stands.
    client
        .own
        .set_divider(client.mirror.view().unwrap(), left, right, part);
    client.own.forget_divider(right, left);
    assert_eq!(drawn(&client), [5000]);
    client
        .own
        .set_divider(client.mirror.view().unwrap(), left, right, part);
    host.does(Request::close(CloseTarget::Block(right), 0));
    let next = host.open(SHELL, at(left, Side::Right));
    client.listen(&host);
    assert_ne!(next, right);
    assert_eq!(drawn(&client), [5000]);
}

/// Keys move it one way and back before the server hears of the first. What
/// the server did with the earlier ones is not drawn on the way, whether the
/// answers come before the views that have them or after.
#[test]
fn a_divider_moved_again_stays_where_it_was_put_last() {
    for answered_first in [true, false] {
        let (mut host, session, left) = Host::with_shell();
        let right = host.open(SHELL, at(left, Side::Right));
        let mut client = Client::new(&host, session);
        let drawn = |client: &Client| {
            let mut out = Vec::new();
            shares(&client.screen().layout, &mut out);
            out
        };
        for part in [4900, 4800, 4900] {
            let part = Share::new(part).unwrap();
            let view = client.mirror.view().unwrap();
            client.own.set_divider(view, left, right, part);
            let operation = host.app_asks(&Request::divider(left, right, part));
            client.own.asked(operation, Then::Divider(left, right));
        }
        let answer = |client: &mut Client| {
            for outcome in &host.outcomes {
                client.own.answered(client.mirror.view().unwrap(), outcome);
            }
        };
        if answered_first {
            answer(&mut client);
        }
        for update in host.sent[&session].clone().into_iter().skip(client.heard) {
            client.heard += 1;
            let _ = client.mirror.update(update);
            client.settle();
            assert_eq!(drawn(&client), [4900], "{answered_first}");
        }
        answer(&mut client);
        assert_eq!(drawn(&client), [4900]);
        // It is the layout's now, so another client may move it.
        host.does(Request::divider(left, right, Share::HALF));
        client.listen(&host);
        assert_eq!(drawn(&client), [5000]);
    }
}

#[test]
fn what_is_not_here_or_closing_can_not_be_shown() {
    let (mut host, session, shell) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let elsewhere = host.session("elsewhere");
    let stranger = host.open(SHELL, new_tab(elsewhere));
    let stranger_tab = host.tab(stranger);
    let tab = host.tab(other);
    host.does(Request::close(CloseTarget::Tab(tab), 5000));
    let mut client = Client::new(&host, session);
    let view = client.mirror.view().unwrap();
    for block in [other, stranger] {
        assert!(!client.own.focus(view, block));
    }
    for tab in [tab, stranger_tab] {
        assert!(!client.own.show_tab(view, tab));
    }
    assert_eq!(client.focused(), Some(shell));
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

/// On screen it is different: what came forward when the chosen one closed
/// was seen, and stays in front when that one is back. Also when the keyboard
/// had already gone, or went, to another spot.
#[test]
fn what_came_forward_on_screen_stays_in_front_after_an_undo() {
    for leaves_first in [false, true] {
        let (mut host, session, top) = Host::with_shell();
        let mate = host.open(SHELL, at(top, Side::Below));
        let chosen = host.open(SHELL, with(mate));
        let mut client = Client::new(&host, session);
        client.focus(mate);
        client.focus(chosen);
        if leaves_first {
            client.focus(top);
        }
        host.does(Request::close(CloseTarget::Block(chosen), 5000));
        client.listen(&host);
        assert_eq!(client.screen().drawn(), [top, mate]);
        client.focus(top);
        host.does(Request::undo_close(None));
        client.listen(&host);
        assert_eq!(client.screen().drawn(), [top, mate], "{leaves_first}");
    }
}
