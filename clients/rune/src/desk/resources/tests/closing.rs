//! Where the keyboard is once a pane or a tab has closed.

use super::*;
use phux_client_runtime::control::Event;
use phux_protocol::wire::frame::CloseReason;

/// Two panes in the first tab, `3` alone in the second; `2` has the keyboard.
fn two_tabs() -> (Arc<Client>, Runtime<Desk>) {
    // A deferred close needs execution identity, not just mirror handles.
    two_tabs_of(&running::<3>())
}

/// Terminals `1..=N` with a live activation, so a close can name them.
fn running<const N: usize>() -> [ResourceRecord; N] {
    mirrors([ResourceKind::Terminal; N]).map(|r| {
        r.with_activation(Some(phux_protocol::wire::frame::ActivationInfo::new(
            phux_protocol::ids::ActivationId::new(1),
            phux_protocol::ids::ServerInstance::new([2; 16]),
            phux_protocol::wire::frame::ExecState::Running,
        )))
    })
}

fn two_tabs_of(records: &[ResourceRecord]) -> (Arc<Client>, Runtime<Desk>) {
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("other".to_owned(), id(3));
    arrangement.active = 0;
    let (client, mut rt) = fixture(records, &arrangement);
    rt.update(|d, _| {
        d.settings.tab_bar = phux_config_core::rune::TabBar::Top;
        d.focus_pane(&id(2));
    });
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(2)));
    (client, rt)
}

fn focus(rt: &Runtime<Desk>) -> Option<ResourceId> {
    let shown = rt.state.connection.shown.as_ref();
    shown.map(|shown| shown.resource.clone())
}

fn press_close(rt: &mut Runtime<Desk>, tab: usize) {
    let key = format!("tab-close-{tab}");
    let (x, y) = rt.find(&key).expect("the tab's close");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0);
    step(rt);
}

fn ended(n: u32) -> Event {
    Event::TerminalClosed {
        terminal_id: id(n),
        exit_status: Some(0),
        signal: None,
        reason: CloseReason::Unknown,
    }
}

fn closed(rt: &mut Runtime<Desk>, client: &Client, n: u32) {
    rt.update(|d, tx| {
        d.apply(client, ended(n), tx);
    });
    step(rt);
}

#[test]
fn closing_another_tab_leaves_the_focused_pane_alone() {
    let (client, mut rt) = two_tabs();
    press_close(&mut rt, 1);
    assert_eq!(rt.state.pending, None);
    assert_eq!(focus(&rt), Some(id(2)), "the press moves nothing");
    closed(&mut rt, &client, 3);
    assert_eq!(focus(&rt), Some(id(2)), "nor does the close");
}

#[test]
fn a_tab_that_asks_before_closing_goes_back_to_the_pane_used_before_it() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| d.settings.confirm_close = true);
    press_close(&mut rt, 1);
    assert!(rt.state.pending.is_some());
    assert_eq!(focus(&rt), Some(id(3)), "the question shows its tab");
    rt.update(|d, _| d.confirm_pending());
    closed(&mut rt, &client, 3);
    assert_eq!(focus(&rt), Some(id(2)), "not the server's pane");
}

#[test]
fn a_split_tab_that_closes_whole_goes_back_to_the_tab_used_before_it() {
    for order in [[3, 4], [4, 3]] {
        let records = mirrors([ResourceKind::Terminal; 4]);
        let mut arrangement = doc(split(1, 2));
        arrangement.add_group("other".to_owned(), id(3));
        arrangement.groups[1].state.tree = Some(split(3, 4));
        arrangement.active = 0;
        let (client, mut rt) = fixture(&records, &arrangement);
        rt.update(|d, _| d.focus_pane(&id(2)));
        step(&mut rt);
        rt.update(|d, _| d.select_tab(1));
        step(&mut rt);
        assert_eq!(focus(&rt), Some(id(3)));
        // Both ends arrive before the window looks again.
        for n in order {
            rt.update(|d, tx| {
                d.apply(&client, ended(n), tx);
            });
        }
        step(&mut rt);
        assert_eq!(focus(&rt), Some(id(2)), "{order:?}");
    }
}

fn sent_commands(client: &Client) -> Vec<Command> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command { command, .. } => Some(command),
            _ => None,
        })
        .collect()
}

/// Organization operations waiting on the server: a close is one.
fn journaled(client: &Client) -> usize {
    client.with_control(|c| c.pending_organization_operations().count())
}

/// How many terminals the commands end.
fn closes(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|command| matches!(command, Command::ResourceTerminate { .. }))
        .count()
}

fn arranged(commands: &[Command]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, Command::ArrangementReplace { .. }))
}

/// Closes the second tab (`3`) with the keyboard on it.
fn close_second_tab(client: &Client, rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.select_tab(1));
    step(rt);
    assert_eq!(focus(rt), Some(id(3)));
    outbound(client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    step(rt);
}

#[test]
fn a_closed_tab_hides_until_cmd_shift_t_brings_it_back() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    let commands = sent_commands(&client);
    assert_eq!(closes(&commands), 0, "nothing ends yet");
    assert!(arranged(&commands), "the tab leaves the layout");
    assert!(rt.state.recently_closed(&id(3)));
    assert_eq!(focus(&rt), Some(id(2)), "back to the tab used before");
    assert!(
        rt.state.addressable().iter().all(|r| r.id != id(3)),
        "a hidden tab is nowhere to go"
    );

    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    step(&mut rt);
    let commands = sent_commands(&client);
    assert!(arranged(&commands), "the tab is put back");
    assert_eq!(closes(&commands), 0);
    assert!(!rt.state.recently_closed(&id(3)));
    assert_eq!(focus(&rt), Some(id(3)), "and shown");

    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    assert!(crate::test_support::notice(&rt.state).contains("No recently closed tab"));
}

#[test]
fn a_closed_tab_ends_once_its_grace_is_over() {
    let (client, mut rt) = two_tabs_of(&running::<3>());
    close_second_tab(&client, &mut rt);
    let before = journaled(&client);
    rt.update(|d, tx| {
        d.poll(10.0, tx);
    });
    assert_eq!(journaled(&client), before, "still in its grace");
    assert!(rt.state.recently_closed(&id(3)));
    let late = 1.0 + crate::desk::tabs::GRACE + 1.0;
    rt.update(|d, tx| {
        d.poll(late, tx);
    });
    assert_eq!(journaled(&client), before + 1, "its terminal is closed");
    assert!(!rt.state.recently_closed(&id(3)));
}

#[test]
fn the_last_tab_closes_at_once() {
    let (client, mut rt) = fixture(&running::<1>(), &doc(LayoutNode::Leaf(id(1))));
    let before = journaled(&client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    assert_eq!(journaled(&client), before + 1, "closed at once");
    assert!(!rt.state.recently_closed(&id(1)));
}

#[path = "closing_authority.rs"]
mod authority;
