//! The phone's Terminal actions on tabs and panes: Close Tab offers an
//! undo, Rename Tab names the pane everyone lists, a split shows its
//! panes, and a running program asks before it closes.

use super::closing::running;
use super::*;
use crate::desk::Pending;
use crate::keys::Shortcut;

fn sent_commands(client: &Client) -> Vec<Command> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command { command, .. } => Some(command),
            _ => None,
        })
        .collect()
}

fn focus(rt: &Runtime<Desk>) -> Option<ResourceId> {
    rt.state
        .connection
        .shown
        .as_ref()
        .map(|s| s.resource.clone())
}

/// `1` alone in the first tab, `2` alone in the second, on the phone; the
/// keyboard was on `1`, then on `2`.
fn two_tabs() -> (Arc<Client>, Runtime<Desk>) {
    two_tabs_of(&mirrors([ResourceKind::Terminal; 2]))
}

fn two_tabs_of(records: &[ResourceRecord]) -> (Arc<Client>, Runtime<Desk>) {
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.add_group("2".to_owned(), id(2));
    arrangement.active = 0;
    let (client, mut rt) = fixture_on(records, &arrangement, true);
    rt.update(|d, _| d.focus_pane(&id(1)));
    step(&mut rt);
    rt.update(|d, _| d.select_tab(1));
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(2)));
    outbound(&client);
    (client, rt)
}

fn arranged(commands: &[Command]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, Command::ArrangementReplace { .. }))
}

fn terminated(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|command| matches!(command, Command::ResourceTerminate { .. }))
        .count()
}

#[test]
fn close_tab_on_the_phone_offers_undo_which_brings_the_same_tab_back() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTab, tx));
    step(&mut rt);
    assert!(
        arranged(&sent_commands(&client)),
        "the tab leaves the layout"
    );
    assert_eq!(focus(&rt), Some(id(1)), "back on the tab used before");
    let offer = rt.state.toasts().front().map(|t| t.options.clone());
    let offer = offer.expect("a pill says the tab closed");
    assert_eq!(offer.text, crate::desk::tabs::TAB_CLOSED);
    assert_eq!(offer.action.map(|(label, _)| label), Some("Undo"));

    let pill = rt.state.toasts().front().map(|t| t.id).unwrap();
    rt.update(|d, _| d.take_offer_of(pill));
    step(&mut rt);
    let commands = sent_commands(&client);
    assert!(arranged(&commands), "the tab is put back");
    assert_eq!(terminated(&commands), 0, "its terminal never ended");
    assert_eq!(focus(&rt), Some(id(2)), "and shown, the same live terminal");
}

#[test]
fn a_phone_app_leaving_the_screen_ends_the_tabs_it_closed() {
    let (client, mut rt) = two_tabs_of(&running::<2>());
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTab, tx));
    step(&mut rt);
    outbound(&client);
    let journaled = || client.with_control(|c| c.pending_organization_operations().count());
    let before = journaled();
    // iOS may end a suspended app before any grace runs out: the closed
    // tab's terminal must not stay running where nobody can see it.
    crate::mobile::set_active(&mut rt, false);
    assert_eq!(journaled(), before + 1, "its terminal is closed");
    assert!(!rt.state.recently_closed(&id(2)));
}

/// The desk of `rt`, moved under Android's hooks.
fn on_android(mut rt: Runtime<Desk>) -> Runtime<Desk> {
    use crate::mobile::{HostKind, Platform};
    let mut desk = std::mem::replace(&mut rt.state, crate::test_support::window());
    let target = phux_client_runtime::Target::uds("/nonexistent");
    desk.native = Some(Platform::new(target, HostKind::Rune));
    crate::handset::tests::hosted(desk)
}

#[test]
fn android_ends_closed_tabs_when_hidden_but_not_under_a_dialog() {
    let (client, mut rt) = two_tabs_of(&running::<2>());
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTab, tx));
    step(&mut rt);
    let mut rt = on_android(rt);
    assert!(rt.state.recently_closed(&id(2)));
    outbound(&client);
    let journaled = || client.with_control(|c| c.pending_organization_operations().count());
    let before = journaled();

    // `onPause` alone: a permission dialog, or the other half of a split.
    rt.window_focus(false);
    assert_eq!(journaled(), before, "still on screen, so Undo still stands");
    assert!(rt.state.recently_closed(&id(2)));
    rt.window_focus(true);
    assert!(rt.state.recently_closed(&id(2)));

    crate::handset::tests::hide(&mut rt);
    assert_eq!(
        journaled(),
        before + 1,
        "the hidden tab's terminal is closed"
    );
    assert!(!rt.state.recently_closed(&id(2)));
}

fn renamed(commands: &[Command]) -> Vec<Option<String>> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::ResourceRename { resource, name, .. } if *resource == key(2) => {
                Some(name.clone())
            }
            _ => None,
        })
        .collect()
}

fn group_names(commands: &[Command]) -> Vec<Option<String>> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::ArrangementReplace { document, .. } => Some(document),
            _ => None,
        })
        .flat_map(|document| document.groups.iter().map(|g| g.name.clone()))
        .collect()
}

fn rename_to(rt: &mut Runtime<Desk>, name: &str) {
    rt.update(|d, tx| d.phone_action(Shortcut::RenameTab, tx));
    assert!(rt.state.connection.tabs.renaming.is_some());
    rt.update(|d, tx| {
        d.connection.tabs.rename_field = rune::TextEdit::new(name.to_owned());
        d.submit_rename(tx);
    });
    step(rt);
}

#[test]
fn saving_a_tab_rename_unedited_leaves_its_pane_named() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, tx| d.phone_action(Shortcut::RenameTab, tx));
    let field = rt.state.connection.tabs.rename_field.text.clone();
    rename_to(&mut rt, &field);
    let commands = sent_commands(&client);
    assert!(
        renamed(&commands).is_empty(),
        "no pane rename: {commands:?}"
    );
    assert!(group_names(&commands).is_empty(), "no arrangement write");
}

#[test]
fn renaming_a_tab_of_one_terminal_names_that_terminal_and_empty_restores_it() {
    let (client, mut rt) = two_tabs();
    rename_to(&mut rt, "logs");
    let commands = sent_commands(&client);
    // The header, Sessions and the palette list panes by their name.
    assert_eq!(renamed(&commands), [Some("logs".to_owned())]);
    assert!(group_names(&commands).contains(&Some("logs".to_owned())));
    // The server's arrangement comes back with the tab named.
    let tabs = &mut rt.state.connection.tabs.list;
    if let Some(tab) = tabs.iter_mut().find(|t| t.active) {
        tab.name = "logs".to_owned();
    }

    rename_to(&mut rt, "  ");
    let commands = sent_commands(&client);
    assert_eq!(renamed(&commands), [None], "its own name again");
    assert_eq!(
        group_names(&commands),
        [Some("mirrors".to_owned()), None],
        "the tab's default name again",
    );
}

#[test]
fn the_rename_sheet_says_what_an_empty_tab_name_does() {
    let (_client, mut rt) = two_tabs();
    rt.update(|d, tx| d.phone_action(Shortcut::RenameTab, tx));
    rt.frame(1.0);
    assert!(rt.find("rename-hint").is_some());
}

/// `1 | 2` in one tab on the phone, `2` shown.
fn split_tab() -> (Arc<Client>, Runtime<Desk>) {
    let records = mirrors([ResourceKind::Terminal; 2]);
    let (client, mut rt) = fixture_on(&records, &doc(split(1, 2)), true);
    rt.update(|d, _| d.focus_pane(&id(2)));
    step(&mut rt);
    (client, rt)
}

#[test]
fn a_split_tab_shows_one_pane_with_a_chip_for_each_and_says_which() {
    let (_client, mut rt) = split_tab();
    assert_eq!(rt.state.phone_pane_place(), Some((2, 2)));
    assert!(rt.find("phone-pane-new").is_some(), "+ splits again");
    let (x, y) = rt.find("phone-pane-chip-0").expect("pane 1's chip");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(1)));
    assert_eq!(rt.state.phone_pane_place(), Some((1, 2)));
}

#[test]
fn closing_a_pane_running_a_program_asks_first() {
    let (client, mut rt) = two_tabs();
    let occupy = |rt: &mut Runtime<Desk>, program: &str| {
        let program = program.to_owned();
        rt.update(move |d, _| {
            let topology = d.connection.topology.as_mut().unwrap();
            for pane in &mut topology.panes {
                pane.foreground = Some(program.clone());
            }
        });
    };
    occupy(&mut rt, "python3");
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTerminal, tx));
    assert_eq!(rt.state.pending, Some(Pending::Close(id(2))));
    assert_eq!(terminated(&sent_commands(&client)), 0);

    rt.update(|d, _| d.pending = None);
    occupy(&mut rt, "-bash");
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTerminal, tx));
    assert_eq!(rt.state.pending, None, "a shell at its prompt just closes");
}

/// [`two_tabs`] in the iPhone app.
fn native_two_tabs() -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    step(&mut rt);
    (client, rt)
}

/// A hardware keyboard takes no rows, so the tab chips stay up while it
/// types; the on-screen keyboard still tucks them away.
#[test]
fn a_hardware_keyboard_keeps_the_tab_chips_up() {
    let (_client, mut rt) = native_two_tabs();
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    step(&mut rt);
    assert!(
        rt.find("phone-tab-0").is_some(),
        "chips up beside a hardware keyboard"
    );
    crate::mobile::keyboard(&mut rt, 300.0, 300.0);
    step(&mut rt);
    assert!(
        rt.find("phone-tab-0").is_none(),
        "typing on glass wants the rows"
    );
}

/// A close's Undo is one small pill that undoes it at a tap, not a card
/// with a full-width Undo bar under it.
#[test]
fn a_phone_close_offers_undo_as_one_small_pill() {
    let (client, mut rt) = native_two_tabs();
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTab, tx));
    step(&mut rt);
    outbound(&client);
    assert!(rt.find("toast-undo").is_some(), "the pill");
    assert!(rt.find("toast-offer").is_none(), "no Undo bar");
    assert!(rt.find("toast-glass").is_none(), "no card");
    let [_, _, w, h] = crate::ui::element(&rt, "toast-undo").rect;
    assert!(w < 200.0 && h <= 48.0, "small: {w}×{h}");
    assert!(crate::mobile::press(&mut rt, "toast-undo"));
    step(&mut rt);
    let commands = sent_commands(&client);
    assert!(arranged(&commands), "the tab is put back");
    assert_eq!(terminated(&commands), 0);
    assert_eq!(focus(&rt), Some(id(2)), "and shown");
}

/// Under Rune's own host (Android) the Undo is the same small pill, drawn by
/// Rune: the terminal's top rows stay in view for the whole time limit.
#[test]
fn a_close_under_runes_host_offers_undo_as_one_small_pill() -> Result<(), String> {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| {
        let target = phux_client_runtime::Target::uds("/tmp/not-used");
        d.native = Some(crate::mobile::Platform::new(
            target,
            crate::mobile::HostKind::Rune,
        ));
    });
    step(&mut rt);
    rt.update(|d, tx| d.phone_action(Shortcut::CloseTab, tx));
    step(&mut rt);
    outbound(&client);
    if rt.find("toast-undo").is_none() || rt.find("toast-offer").is_some() {
        return Err("a pill, not a card with an Undo bar".to_owned());
    }
    let [_, _, w, h] = crate::ui::element(&rt, "toast-undo").rect;
    if !(w < 200.0 && h <= 48.0) {
        return Err(format!("small: {w}×{h}"));
    }
    if !rt.accessibility_action("toast-undo", rune::a11y::Action::Click, None) {
        return Err("the pill takes a tap".to_owned());
    }
    step(&mut rt);
    let commands = sent_commands(&client);
    if !arranged(&commands) || terminated(&commands) != 0 {
        return Err(format!("the tab is put back: {commands:?}"));
    }
    if focus(&rt) != Some(id(2)) {
        return Err("and shown".to_owned());
    }
    Ok(())
}

/// The session overview names every tab of the session you're in, and a
/// tap on one opens it.
#[test]
fn the_overview_shows_every_tab_of_the_session() {
    let (_client, mut rt) = native_two_tabs();
    rt.update(|d, _| d.open_phone_switcher());
    step(&mut rt);
    assert!(
        rt.find("phone-switcher-tab-1").is_some(),
        "the tab on screen"
    );
    let (x, y) = rt.find("phone-switcher-tab-0").expect("and the other");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(1)));
    assert!(rt.state.phone_page().is_none(), "back on the terminal");
}
