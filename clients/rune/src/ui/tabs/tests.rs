use super::*;

fn named(count: u8, active: u8) -> Vec<Tab> {
    (0..count)
        .map(|i| Tab {
            stacked: Vec::new(),
            locked: false,
            id: [i; 16],
            name: format!("a tab with a long name {i}"),
            resources: Vec::new(),
            active: i == active,
        })
        .collect()
}

fn laid_out(count: u8, active: u8, window: (f32, f32)) -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    // `auto` puts the tabs in the title bar while the sidebar is folded.
    desk.sidebar_open = false;
    desk.connection.tabs.list = named(count, active);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, window, rune::Env::new(false, 1.0));
    // Let the bar report its room and reveal the active tab.
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    rt
}

#[test]
fn a_crowd_of_tabs_never_runs_under_the_window_controls() {
    for (count, window) in [
        (3, (760.0, 500.0)),
        (12, (760.0, 500.0)),
        (30, (640.0, 400.0)),
    ] {
        let rt = laid_out(count, 1, window);
        assert!(
            rt.state.connection.tabs.room > 0.0,
            "the bar reported its room"
        );
        let add = rt.presented("tab-new").expect("the new-tab button").0;
        let bell = rt.presented("news-button").expect("the bell").0;
        let strip = rt.presented(Desk::TAB_STRIP).expect("the tab viewport").0;
        assert!(strip[0] + strip[2] <= add[0] + 0.5);
        assert!(
            add[0] + add[2] <= bell[0],
            "{count} tabs: new-tab ends at {}, the bell starts at {}",
            add[0] + add[2],
            bell[0]
        );
    }
}

fn assert_tab_visible(rt: &rune::Runtime<Desk>, key: &str) {
    let strip = rt.presented(Desk::TAB_STRIP).expect("the tab viewport").0;
    let tab = rt.presented(key).expect(key).0;
    assert!(
        tab[0] >= strip[0] - 0.5 && tab[0] + tab[2] <= strip[0] + strip[2] + 0.5,
        "{key} {tab:?} should be inside {strip:?}"
    );
}

#[test]
fn the_last_active_tab_is_revealed_and_the_first_is_still_reachable() {
    let mut rt = laid_out(30, 29, (640.0, 400.0));
    assert_tab_visible(&rt, "tab-29");
    let add = rt.presented("tab-new").expect("the new-tab button").0;
    let [x, y, w, h] = rt.presented(Desk::TAB_STRIP).expect("the tab viewport").0;
    assert!(rt.presented("tab-0").expect("the first tab").0[0] < x);

    // Remember this selection before scrolling away from it by hand.
    rt.update(crate::desk::Desk::reveal_active_tab);
    rt.frame(4.0);
    rt.wheel_xy(x + w / 2.0, y + h / 2.0, 10_000.0, 0.0);
    rt.frame(5.0);
    rt.update(crate::desk::Desk::reveal_active_tab);
    rt.frame(6.0);
    assert_tab_visible(&rt, "tab-0");
    assert_eq!(rt.presented("tab-new").expect("the new-tab button").0, add);

    // The strip is still one keyboard group, including tabs outside the viewport.
    assert!(rt.accessibility_action("tab-0", rune::a11y::Action::Focus, None));
    rt.key(keys::plain(rune::Key::End));
    rt.frame(7.0);
    assert!(crate::ui::element(&rt, "tab-29").focused);
    assert_tab_visible(&rt, "tab-29");
}

#[test]
fn a_selection_from_outside_the_strip_reveals_the_new_active_tab() {
    let mut rt = laid_out(30, 0, (640.0, 400.0));
    let strip = rt.presented(Desk::TAB_STRIP).expect("the tab viewport").0;
    assert!(rt.presented("tab-23").expect("an overflow tab").0[0] > strip[0] + strip[2]);
    rt.update(|d, tx| {
        d.connection.tabs.list[0].active = false;
        d.connection.tabs.list[23].active = true;
        d.reveal_active_tab(tx);
    });
    for frame in 4..8 {
        rt.frame(f64::from(frame));
    }
    assert_tab_visible(&rt, "tab-23");
}

#[test]
fn a_folded_sidebar_keeps_a_hover_toolbar_and_its_tabs_shown() {
    use crate::test_support::tab;
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.settings.title_bar = phux_config_core::rune::TitleBar::Hover;
    desk.connection.tabs.list = vec![tab(0, true), tab(1, false)];
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    rt.pointer_move(600.0, 400.0);
    rt.frame(0.0);
    rt.frame(1.0);
    assert!(
        rt.find("tab-new").is_some(),
        "tabs shown away from the edge"
    );
    rt.update(|d, _| d.toggle_folded_tabs());
    rt.frame(2.0);
    rt.frame(3.0);
    assert!(
        rt.find("tab-new").is_none(),
        "the switch hands them back to hover"
    );
}

#[test]
fn a_folded_sidebar_lends_the_title_bar_its_host_palette_and_inbox() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = true;
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    crate::test_support::drive::settle(&mut rt);
    let head = [
        "titlebar-machine-switch",
        "titlebar-search",
        "titlebar-inbox",
    ];
    for key in head {
        assert!(
            rt.find(key).is_none(),
            "the docked sidebar has its own {key}"
        );
    }
    rt.update(|d, _| d.set_sidebar_open(false));
    crate::test_support::drive::settle(&mut rt);
    assert!(!rt.state.sidebar_shown());
    for key in head {
        let at = rt.presented(key).map(|(rect, ..)| rect);
        assert!(
            at.is_some_and(|[x, y, ..]| x >= 0.0 && y < 60.0),
            "{key} on screen in the folded title bar: {at:?}"
        );
    }
}

#[test]
fn compact_hover_toolbar_keeps_both_rows_under_the_pointer() {
    use crate::test_support::{drive::run_frames, tab};
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.settings.title_bar = phux_config_core::rune::TitleBar::Hover;
    desk.settings.chrome.folded_tabs = false;
    desk.connection.tabs.list = vec![tab(0, true), tab(1, false)];
    let mut rt = crate::test_support::app(desk, (380.0, 360.0), 1.0);
    rt.set_system_reduced_motion(true);
    run_frames(&mut rt, 4);
    rt.pointer_move(180.0, 2.0);
    run_frames(&mut rt, 4);
    let [_, y, _, height] = rt.presented("toolbar-reveal").unwrap().0;
    let (px, py) = rt.find("tab-new").unwrap();
    assert!(py < y + height, "tab at {py} outside {height}pt reveal");
    rt.pointer_move(px, py);
    run_frames(&mut rt, 4);
    assert!(rt.find("tab-new").is_some());
    rt.pointer_move(px, 310.0);
    run_frames(&mut rt, 4);
    assert!(rt.find("tab-new").is_none());
}

#[test]
fn the_active_tab_fits_beside_native_controls_at_maximum_zoom() {
    let mut rt = laid_out(30, 29, (520.0, 360.0));
    rt.set_titlebar_inset(crate::DESKTOP_CHROME.titlebar_inset());
    rt.update(|d, _| d.set_interface_size(Some(200)));
    for frame in 4..9 {
        rt.frame(f64::from(frame));
    }
    assert_tab_visible(&rt, "tab-29");
    let close = crate::ui::element(&rt, "tab-close-29");
    assert_eq!(close.rect, close.visible);
}

#[test]
fn a_folded_sidebar_keeps_the_first_tab_focusable_and_the_sidebar_reachable() {
    use crate::test_support::drive::settle;
    use phux_config_core::rune::{TabBar, TitleBar};
    let mut rt = laid_out(1, 0, (1100.0, 720.0));
    assert!(rt.find("tab-0").is_some(), "folded, the one tab is on top");
    rt.update(|d, _| {
        d.settings.tab_bar = TabBar::Auto;
        d.settings.title_bar = TitleBar::Shown;
        d.set_sidebar_open(true);
    });
    settle(&mut rt);
    assert!(
        rt.find("tab-0").is_none(),
        "docked, one tab is the sidebar's row"
    );
    rt.update(|d, _| d.set_sidebar_open(false));
    settle(&mut rt);
    assert!(!rt.state.sidebar_shown());
    assert!(rt.find("tab-0").unwrap().1 < 50.0);
    assert!(rt.find("tab-new").is_some());
    rt.update(|d, tx| d.shortcut(Shortcut::FocusNextRegion, tx));
    settle(&mut rt);
    assert!(crate::ui::element(&rt, "tab-0").focused);
    let (x, y) = rt.find("sidebar-toggle").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.sidebar_shown());
    assert!(!rt.state.tabs_folded());
    assert!(rt.find("tab-0").is_none());
    assert_eq!(rt.state.connection.tabs.list.len(), 1);
}

#[test]
fn the_tab_bar_goes_where_the_file_puts_it() {
    use phux_config_core::rune::{TabBar, TitleBar};
    fn at(tab_bar: TabBar, title_bar: TitleBar, open: bool) -> (Option<f32>, bool) {
        let mut desk = crate::test_support::settings_window();
        desk.settings_open = false;
        desk.sidebar_open = open;
        desk.settings.tab_bar = tab_bar;
        desk.settings.title_bar = title_bar;
        desk.connection.tabs.list = named(3, 0);
        let window = (900.0, 500.0);
        let env = rune::Env::new(false, 1.0);
        let mut rt = crate::test_support::runtime(desk, crate::ui::view, window, env);
        for frame in 0..4 {
            rt.frame(f64::from(frame));
        }
        let tab = rt.presented("tab-0").map(|(rect, ..)| rect[1]);
        (tab, rt.find("settings-button").is_some())
    }
    let bars = |tab_bar, title_bar| at(tab_bar, title_bar, true);
    let folded = |tab_bar| at(tab_bar, TitleBar::Shown, false).0;
    let (top, titled) = bars(TabBar::Top, TitleBar::Shown);
    let (bottom, _) = bars(TabBar::Bottom, TitleBar::Shown);
    assert!(titled && bottom.expect("bottom tabs") > top.expect("top tabs") + 300.0);
    assert_eq!(bars(TabBar::Hidden, TitleBar::Shown).0, None);
    let (row, titled) = bars(TabBar::Top, TitleBar::Hidden);
    assert!(!titled && row.expect("tabs on a row of their own") < 40.0);
    // `auto`: the docked sidebar's rows are the tabs; folded, the
    // title bar holds them.
    assert_eq!(bars(TabBar::Auto, TitleBar::Shown).0, None);
    assert_eq!(folded(TabBar::Auto), top);
}

#[test]
fn the_active_tab_keeps_its_name_in_a_crowd() {
    let rt = laid_out(12, 5, (900.0, 500.0));
    let active = rt.presented("tab-5").expect("the active tab").0;
    let resting = rt.presented("tab-0").expect("a resting tab").0;
    assert!(active[2] >= FIT.active_least - 0.5, "active: {active:?}");
    assert!(resting[2] < active[2], "resting: {resting:?}");
    assert!(resting[2] >= FIT.narrowest - 0.5, "resting: {resting:?}");
    let name = rt
        .elements()
        .into_iter()
        .find(|el| el.text.as_deref() == Some("a tab with a long name 0"))
        .expect("the resting tab's name");
    assert!(
        name.rect[2] >= resting[2] - SPACE.s2 - 0.5,
        "compact tab spends its inner width on the label: {name:?}"
    );
}

#[test]
fn tabs_share_the_room_and_stop_at_their_widest() {
    let Fit {
        widest,
        narrowest,
        active_least,
        ..
    } = FIT;
    assert_eq!(FIT.share(0.0, 3), widest, "before the bar is laid out");
    assert_eq!(FIT.share(2000.0, 2), widest);
    let even = FIT.share(600.0, 3);
    assert!((active_least..widest).contains(&even), "{even}");
    // Past an even split the active tab keeps its least first.
    let squeezed = FIT.share(960.0, 8);
    assert!(
        squeezed > narrowest && squeezed < active_least,
        "{squeezed}"
    );
    assert_eq!(FIT.share(100.0, 20), narrowest);
}

#[test]
fn a_screen_reader_hears_each_tab_selected_with_its_close_and_rename() {
    let mut rt = laid_out(3, 1, (1100.0, 720.0));
    let tree = rt.accessibility_json();
    let strip = crate::ui::keyed(&tree, Desk::TAB_STRIP).expect("the strip");
    assert_eq!(
        (&strip["role"], &strip["name"]),
        (&"tab-list".into(), &"Tabs".into())
    );
    for index in 0..3 {
        let tab = crate::ui::keyed(&tree, &element_keys::tab(index)).expect("a tab");
        assert_eq!(tab["role"], "tab", "{tab}");
        assert_eq!(tab["name"], format!("a tab with a long name {index}"));
        let selected = if index == 1 { "selected" } else { "unselected" };
        assert!(
            tab["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == selected),
            "{tab}"
        );
        assert!(
            tab["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == "click"),
            "{tab}"
        );
        let actions: Vec<_> = (tab["customActions"]
            .as_array()
            .expect("custom actions")
            .iter())
        .map(|a| a["description"].as_str().unwrap_or_default())
        .collect();
        let mut want = vec!["Rename tab"];
        want.extend((index > 0).then_some("Move tab left"));
        want.extend((index < 2).then_some("Move tab right"));
        want.push("Close tab");
        assert_eq!(actions, want, "{tab}");
    }
    // Rename, from the reader, opens that tab's rename field.
    let tab = crate::ui::keyed(&tree, &element_keys::tab(2))
        .cloned()
        .unwrap();
    let rename = i32::try_from(tab["customActions"][0]["id"].as_i64().unwrap()).unwrap();
    assert!(rt.find("rename-field").is_none());
    assert!(rt.accessibility_action(
        &element_keys::tab(2),
        rune::a11y::Action::CustomAction,
        Some(rune::a11y::ActionData::CustomAction(rename)),
    ));
    rt.frame(5.0);
    assert!(rt.find("rename-field").is_some());
}

/// A reader's "Move tab right" reaches the move; offline, with no server
/// to write to, it says the tab stayed put rather than where it went
/// (`desk::reorder::tests::keyed` hears a connected move land).
#[test]
fn a_tab_moved_by_a_reader_offline_says_it_did_not_move() {
    let mut rt = laid_out(3, 0, (1100.0, 720.0));
    let tree = rt.accessibility_json();
    let tab = crate::ui::keyed(&tree, &element_keys::tab(0))
        .cloned()
        .unwrap();
    let right = (tab["customActions"].as_array().unwrap().iter())
        .find(|a| a["description"] == "Move tab right")
        .expect("move right");
    let id = i32::try_from(right["id"].as_i64().unwrap()).unwrap();
    assert!(rt.accessibility_action(
        &element_keys::tab(0),
        rune::a11y::Action::CustomAction,
        Some(rune::a11y::ActionData::CustomAction(id)),
    ));
    rt.frame(5.0);
    let said = rt.accessibility_json().to_string();
    assert!(said.contains("Tab not moved"), "{said}");
    assert!(!said.contains("Moved to position"), "{said}");
}

/// ⌃F6 walks the drawn landmarks: the sidebar is folded here, so the tabs,
/// then the terminals (the keyboard back to the terminal), then round.
#[test]
fn focus_next_region_walks_the_drawn_landmarks() {
    let mut rt = laid_out(3, 1, (1100.0, 720.0));
    let step = |rt: &mut rune::Runtime<Desk>, action, at: f64| {
        rt.update(|d, tx| d.shortcut(action, tx));
        rt.frame(at);
        rt.frame(at + 0.1);
    };
    step(&mut rt, crate::keys::Shortcut::FocusNextRegion, 5.0);
    assert!(
        crate::ui::element(&rt, &element_keys::tab(1)).focused,
        "the active tab"
    );
    step(&mut rt, crate::keys::Shortcut::FocusNextRegion, 6.0);
    assert!(
        !crate::ui::element(&rt, &element_keys::tab(1)).focused,
        "the terminals"
    );
    step(&mut rt, crate::keys::Shortcut::FocusPreviousRegion, 7.0);
    assert!(
        crate::ui::element(&rt, &element_keys::tab(1)).focused,
        "back to the tabs"
    );
    let tree = rt.accessibility_json().to_string();
    assert!(
        tree.contains("\"role\":\"main\""),
        "the terminals' landmark: {tree}"
    );
}

/// Save and Cancel draw their keys as keycaps beside the words, as the
/// confirmation sheet does; nothing spells a key in parentheses. A tab
/// with only an automatic name opens on an empty field whose placeholder
/// is that name, with a caption saying an empty name gives it back.
#[test]
fn rename_buttons_show_keycaps_not_parenthesised_keys() {
    let mut rt = laid_out(3, 1, (900.0, 600.0));
    rt.update(|d, _| d.connection.tabs.list[1].name = "2".to_owned());
    rt.update(|d, _| d.rename_tab(1));
    rt.frame(5.0);
    assert_eq!(rt.state.connection.tabs.rename_field.text, "", "automatic");
    let texts: Vec<String> = (rt.elements().iter())
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(texts.iter().all(|t| !t.contains('(')), "{texts:?}");
    for (word, cap) in [("Save", "↩"), ("Cancel", "⎋")] {
        assert!(texts.iter().any(|t| t == word), "{texts:?}");
        let cap = if cfg!(target_os = "macos") {
            cap
        } else if word == "Save" {
            "Return"
        } else {
            "Esc"
        };
        assert!(texts.iter().any(|t| t == cap), "{cap}: {texts:?}");
    }
    assert!(rt.find("rename-caption").is_some());
    // A tab with a name of its own opens on it, all of it selected.
    rt.update(|d, _| d.cancel_rename());
    rt.update(|d, _| d.rename_tab(0));
    rt.frame(6.0);
    let field = &rt.state.connection.tabs.rename_field;
    assert_eq!(field.text, "a tab with a long name 0");
    // A session always has a name: no caption.
    rt.update(|d, _| d.cancel_rename());
    let key = phux_protocol::ids::SessionKey::new([1; 16]).expect("a key");
    rt.update(|d, _| d.rename_session(key, "work"));
    rt.frame(7.0);
    assert!(rt.find("rename-field").is_some());
    assert!(rt.find("rename-caption").is_none());
}

/// Rename Tab from the palette takes typing at once, as the chord and a
/// double click do: the keyboard lands in the field, not the sheet's
/// buttons, and Return saves what was typed (#2798).
#[test]
fn rename_from_the_palette_takes_typing() {
    use rune::Key;
    let mut rt = laid_out(3, 1, (1100.0, 720.0));
    rt.on_key = Some(Desk::key);
    rt.update(|d, _| d.toggle_palette());
    rt.frame(10.0);
    rt.key(crate::keys::plain(Key::Text("rename tab".into())));
    rt.frame(11.0);
    let first = rt.state.palette_hits()[0].item.target.clone();
    assert_eq!(
        first,
        crate::palette::Target::Action(crate::keys::Shortcut::RenameTab)
    );
    rt.key(crate::keys::plain(Key::Enter));
    for frame in 12..16 {
        rt.frame(f64::from(frame));
    }
    assert!(
        rt.state.connection.tabs.renaming.is_some(),
        "the sheet is up"
    );
    rt.update(|_, tx| assert_eq!(tx.focused(), Some("rename-field")));
    rt.key(crate::keys::plain(Key::Text("logs".into())));
    rt.frame(16.0);
    assert_eq!(rt.state.connection.tabs.rename_field.text, "logs");
}

/// A background tab that printed what nobody has seen wears a quiet dot,
/// and says so, until someone looks.
#[test]
fn a_background_tab_with_unseen_output_wears_a_dot_until_seen() {
    use crate::test_support::server;
    use phux_protocol::wire::frame::PaneUnseen;

    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    let panes = (1..=2).map(|id| server::bare_pane(id, 1, "work")).collect();
    let mut topology = crate::desk::topology(vec![server::session(1, "work", 2)], panes);
    server::terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    let mut tabs = named(2, 0);
    for (tab, id) in tabs.iter_mut().zip(1..) {
        tab.resources = vec![ResourceId::local(id)];
    }
    desk.connection.tabs.list = tabs;
    let printed = ResourceId::local(2);
    desk.activities.marked(&printed, Some(PaneUnseen::Output));
    let window = (1100.0, 720.0);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, window, rune::Env::new(false, 1.0));
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "tab-unread").is_some(), "dotted");
    let said = crate::ui::element(&rt, "tab-1").label;
    assert!(said.is_some_and(|l| l.ends_with(", new output")));
    rt.update(move |d, _| d.activities.seen(&printed));
    for frame in 4..8 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "tab-unread").is_none(), "seen");
}
