//! The tab and pane menus: closing other tabs or those to the right with
//! each one's reopen grace, a right-click that leaves the tab where it is,
//! moving a pane into its own tab, and closing the other panes.

use super::*;
use crate::desk::{MenuEntry, MenuFor, Pending};

/// Terminals `1..=4`, live, so a close names them.
fn records() -> [ResourceRecord; 4] {
    mirrors([ResourceKind::Terminal; 4]).map(|r| {
        r.with_activation(Some(phux_protocol::wire::frame::ActivationInfo::new(
            phux_protocol::ids::ActivationId::new(1),
            phux_protocol::ids::ServerInstance::new([2; 16]),
            phux_protocol::wire::frame::ExecState::Running,
        )))
    })
}

/// `[1|2]`, `[3]` and `[4]`; `2` has the keyboard.
fn three_tabs() -> (Arc<Client>, Runtime<Desk>) {
    let records = records();
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("three".to_owned(), id(3));
    arrangement.add_group("four".to_owned(), id(4));
    arrangement.active = 0;
    let (client, mut rt) = fixture(&records, &arrangement);
    rt.update(|d, _| {
        d.settings.tab_bar = phux_config_core::rune::TabBar::Top;
        d.focus_pane(&id(2));
    });
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(2)));
    assert_eq!(rt.state.connection.tabs.list.len(), 3);
    let _ = outbound(&client);
    (client, rt)
}

fn focus(rt: &Runtime<Desk>) -> Option<ResourceId> {
    rt.state
        .connection
        .shown
        .as_ref()
        .map(|s| s.resource.clone())
}

fn tab_id(rt: &Runtime<Desk>, index: usize) -> [u8; 16] {
    rt.state.connection.tabs.list[index].id
}

fn commands(client: &Client) -> Vec<Command> {
    (outbound(client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::Command { command, .. } => Some(command),
            _ => None,
        })
        .collect()
}

fn replaced(commands: &[Command]) -> usize {
    (commands.iter())
        .filter(|c| matches!(c, Command::ArrangementReplace { .. }))
        .count()
}

fn terminated(commands: &[Command]) -> usize {
    (commands.iter())
        .filter(|c| matches!(c, Command::ResourceTerminate { .. }))
        .count()
}

/// The groups' leaves, in order.
fn groups(doc: &ArrangementDoc) -> Vec<Vec<ResourceId>> {
    (doc.groups.iter())
        .map(|g| g.state.tree.iter().flat_map(leaves).collect())
        .collect()
}

/// What went out, with the arrangement it wrote last (if any) accepted, as
/// the server would, so the replica holds it.
fn accept(client: &Client) -> (Vec<Command>, Option<Vec<Vec<ResourceId>>>) {
    let sent = commands(client);
    let written = (sent.iter()).rev().find_map(|command| match command {
        Command::ArrangementReplace { document, .. } => Some(document.clone()),
        _ => None,
    });
    let records = records();
    let handles = HandleMap::from_pairs(records.iter().map(|r| (r.key, r.live.clone())));
    let doc = written.map(|document| {
        let (doc, _) = phux_client_core::layout::wire::from_protocol(&document, &handles);
        install_arrangement(client, &records, &doc);
        doc
    });
    (sent, doc.as_ref().map(groups))
}

fn reopen(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    step(rt);
}

#[test]
fn close_other_tabs_retires_every_other_tab_with_grace() {
    let (client, mut rt) = three_tabs();
    let first = tab_id(&rt, 0);
    rt.update(|d, _| d.close_other_tabs(Some(first)));
    assert_eq!(rt.state.pending, None, "idle tabs close without asking");
    let (sent, written) = accept(&client);
    assert_eq!(replaced(&sent), 1, "one write hides both");
    assert_eq!(terminated(&sent), 0, "nothing ends yet");
    assert_eq!(written, Some(vec![vec![id(1), id(2)]]));
    step(&mut rt);
    assert!(rt.state.recently_closed(&id(3)) && rt.state.recently_closed(&id(4)));
    assert_eq!(focus(&rt), Some(id(2)), "the kept tab stays on screen");

    // Each comes back on its own, leftmost first, where it stood.
    reopen(&mut rt);
    assert!(!rt.state.recently_closed(&id(3)) && rt.state.recently_closed(&id(4)));
    let (_, written) = accept(&client);
    assert_eq!(written, Some(vec![vec![id(1), id(2)], vec![id(3)]]));
    reopen(&mut rt);
    assert!(!rt.state.recently_closed(&id(4)));
    let (_, written) = accept(&client);
    let all = vec![vec![id(1), id(2)], vec![id(3)], vec![id(4)]];
    assert_eq!(written, Some(all), "each back where it stood");
}

#[test]
fn close_tabs_to_the_right_keeps_left_tabs() {
    let (client, mut rt) = three_tabs();
    let middle = tab_id(&rt, 1);
    rt.update(|d, _| d.close_tabs_to_right(Some(middle)));
    assert!(rt.state.recently_closed(&id(4)));
    assert!(!rt.state.recently_closed(&id(3)), "the tab itself stays");
    let (_, written) = accept(&client);
    assert_eq!(written, Some(vec![vec![id(1), id(2)], vec![id(3)]]));
}

#[test]
fn busy_tabs_ask_once_for_all_of_them() {
    let (_client, mut rt) = three_tabs();
    rt.update(|d, _| d.settings.confirm_close = true);
    let first = tab_id(&rt, 0);
    rt.update(|d, _| d.close_other_tabs(Some(first)));
    assert_eq!(
        rt.state.pending,
        Some(Pending::CloseTabs(vec![vec![id(3)], vec![id(4)]]))
    );
    assert_eq!(focus(&rt), Some(id(2)), "asking shows nothing else");
    rt.update(|d, _| d.confirm_pending());
    step(&mut rt);
    assert!(rt.state.recently_closed(&id(3)) && rt.state.recently_closed(&id(4)));
}

#[test]
fn right_click_on_background_tab_does_not_select_it() {
    let (_client, mut rt) = three_tabs();
    let (x, y) = rt.find("tab-1").expect("the second tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    step(&mut rt);
    assert!(rt.state.pointer.menu.is_some(), "its menu opens");
    assert_eq!(rt.state.pointer.menu_for, MenuFor::Tab(tab_id(&rt, 1)));
    assert_eq!(focus(&rt), Some(id(2)), "and the tab on screen stays");

    let titles: Vec<_> = (rt.state.context_entries().into_iter())
        .map(|entry| match entry {
            MenuEntry::Row(row) => row.title,
            MenuEntry::Separator => "-".to_owned(),
            MenuEntry::Submenu(title, _) => format!("{title} >"),
        })
        .collect();
    assert_eq!(
        titles,
        [
            "Rename Tab…",
            "Lock Tab",
            "-",
            "Close Other Tabs",
            "Close Tabs to the Right",
            "Close Tab"
        ]
    );

    let close = (rt.elements().into_iter())
        .find(|e| e.role == "menuitem" && e.label.as_deref() == Some("Close Tab"))
        .and_then(|e| e.key)
        .expect("a Close Tab row");
    let (x, y) = rt.find(&close).expect("drawn");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    step(&mut rt);
    assert!(rt.state.pointer.menu.is_none());
    assert!(
        rt.state.recently_closed(&id(3)),
        "that tab, not the shown one"
    );
    assert_eq!(focus(&rt), Some(id(2)));
}

#[test]
fn break_pane_to_tab_moves_leaf_into_new_group() {
    let (client, mut rt) = three_tabs();
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::BreakPaneToTab, tx));
    let (_, written) = accept(&client);
    let moved = vec![vec![id(1)], vec![id(2)], vec![id(3)], vec![id(4)]];
    assert_eq!(written, Some(moved), "beside the tab it left");
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(2)), "still focused, in its own tab");

    // Alone in its tab, it stays.
    let _ = outbound(&client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::BreakPaneToTab, tx));
    assert_eq!(replaced(&commands(&client)), 0);
    assert!(crate::test_support::notice(&rt.state).contains("to itself"));
}

#[test]
fn close_other_panes_keeps_the_focused_one() {
    let (client, mut rt) = three_tabs();
    rt.update(|d, _| d.settings.confirm_close = true);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseOtherPanes, tx));
    assert_eq!(rt.state.pending, Some(Pending::ClosePanes(vec![id(1)])));
    let _ = outbound(&client);
    rt.update(|d, _| d.confirm_pending());
    let (sent, _) = accept(&client);
    assert_eq!(terminated(&sent), 1, "the other pane is asked to close");
    assert_eq!(focus(&rt), Some(id(2)));
}

#[test]
fn the_pane_menu_offers_zoom_and_moves_in_its_groups() {
    let (_client, rt) = three_tabs();
    let titles: Vec<_> = (rt.state.context_entries().into_iter())
        .map(|entry| match entry {
            MenuEntry::Row(row) => row.title,
            _ => "-".to_owned(),
        })
        .collect();
    let at = |t: &str| titles.iter().position(|x| x == t).expect(t);
    assert!(at("Split Down") < at("Zoom Pane"));
    assert_eq!(at("Move Pane to New Tab"), at("Zoom Pane") + 1);
    assert_eq!(titles[at("Move Pane to New Tab") + 1], "-");
    assert_eq!(at("Close Pane"), at("Close Other Panes") + 1);
}

/// The pane menu's rows, each with whether it can be picked.
fn pane_rows(rt: &Runtime<Desk>) -> Vec<(String, bool)> {
    (rt.state.context_entries().into_iter())
        .filter_map(|entry| match entry {
            MenuEntry::Row(row) => Some((row.title, !row.disabled)),
            _ => None,
        })
        .collect()
}

fn offered(rt: &Runtime<Desk>, title: &str) -> bool {
    (pane_rows(rt).into_iter())
        .find(|(t, _)| t == title)
        .unwrap_or_else(|| panic!("a {title} row"))
        .1
}

fn command_title(action: crate::keys::Shortcut) -> &'static str {
    crate::keys::command(action).expect("a command").title
}

#[test]
fn the_pane_menu_greys_out_what_has_nothing_to_act_on() {
    use crate::keys::Shortcut;
    let (_client, mut rt) = three_tabs();
    // In `[1|2]` the pane's arrangement can change.
    let arrangement = [
        Shortcut::CloseOtherPanes,
        Shortcut::ZoomPane,
        Shortcut::BreakPaneToTab,
    ];
    for action in arrangement {
        assert!(offered(&rt, command_title(action)), "{action:?} in a split");
    }
    assert!(
        !offered(&rt, command_title(Shortcut::Copy)),
        "nothing is selected"
    );
    assert!(offered(&rt, command_title(Shortcut::Paste)));
    assert!(offered(&rt, command_title(Shortcut::SplitRight)));
    assert!(
        !offered(&rt, command_title(Shortcut::SplitOnHost)),
        "no other machine is linked"
    );

    // Alone in its tab, a pane has no others to close, zoom past or leave.
    rt.update(|d, _| d.select_tab(1));
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(3)));
    for action in arrangement {
        let title = command_title(action);
        assert!(!offered(&rt, title), "{action:?} with one pane");
    }
    assert!(offered(&rt, command_title(Shortcut::CloseTerminal)));
}

/// Terminals 1 and 2 in a tab each; 3 is in none and on screen, as after an
/// older app opened it, or a script did.
fn a_pane_in_no_tab() -> (Arc<Client>, Runtime<Desk>) {
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.add_group("two".to_owned(), id(2));
    arrangement.active = 0;
    let (client, mut rt) = fixture(&records(), &arrangement);
    rt.update(|d, _| {
        d.settings.confirm_close = true;
        d.show(&id(3), "work");
    });
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(3)));
    let _ = outbound(&client);
    (client, rt)
}

/// No tab is the active one, so Close Tab means the pane on screen, never
/// the first tab.
#[test]
fn close_tab_never_closes_a_tab_the_pane_on_screen_is_not_in() {
    let (_client, mut rt) = a_pane_in_no_tab();
    assert!(rt.state.connection.tabs.list.iter().all(|tab| !tab.active));
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    assert_eq!(rt.state.pending, Some(Pending::Close(id(3))));
}

/// "Other", "to the right" and the tab to rename or lock have no tab to
/// start from; stepping starts at an end.
#[test]
fn tab_commands_do_not_start_from_a_tab_the_pane_is_not_in() {
    use crate::keys::Shortcut;
    let (client, mut rt) = a_pane_in_no_tab();
    rt.update(|d, _| {
        d.close_other_tabs(None);
        d.close_tabs_to_right(None);
        d.rename_active_tab();
        d.toggle_tab_lock();
    });
    assert_eq!(rt.state.pending, None);
    assert_eq!(rt.state.connection.tabs.renaming, None);
    assert!(outbound(&client).is_empty());
    rt.update(|d, tx| d.shortcut(Shortcut::NextTab, tx));
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(1)));
}

/// On the phone a conversation is what is on screen, not its terminal; it is
/// still in that terminal's tab.
#[test]
fn a_conversation_on_the_phone_keeps_its_terminals_tab_active() {
    use phux_client_runtime::control::{AgentSessionDescriptor, ResourceDescriptor};
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.add_group("two".to_owned(), id(2));
    arrangement.active = 0;
    let (client, mut rt) = fixture(&records(), &arrangement);
    rt.update(|d, _| {
        d.phone = Some(crate::desk::phone::Phone::default());
        let topology = d.connection.topology.as_mut().unwrap();
        let session_id = topology.pane(&id(2)).unwrap().session_id;
        topology.agent_sessions.push(AgentSessionDescriptor {
            id: id(42),
            parent: Some(id(2)),
            provider: Some("opencode".into()),
            native_id: Some("ses_two".into()),
            state: Some("working".into()),
        });
        topology.resources.push(ResourceDescriptor {
            id: id(42),
            kind: ResourceKind::AgentSession,
            session_id,
            parent: Some(id(2)),
            title: None,
            cells: None,
        });
        d.show(&id(42), "work");
        assert_eq!(d.shown_resource(), Some(&id(42)));
        d.sync_tabs(&client, &[id(1), id(2), id(3)]);
        let active = d.connection.tabs.list.iter().map(|tab| tab.active);
        assert_eq!(active.collect::<Vec<_>>(), [false, true]);
    });
}
