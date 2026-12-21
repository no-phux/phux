//! The geometry and semantics behind the visual hierarchy, not pixel goldens.
use super::*;

use crate::ui::element;

#[test]
fn large_session_names_get_the_full_measure_above_touch_actions() {
    let (_, mut rt) = detailed_at((320, 568), 2.0);
    rt.update(|d, _| {
        d.set_accessibility(false, text_size(true));
        d.open_phone_sessions();
    });
    settle_ticks(&mut rt);
    let name = element(&rt, "phone-session-2").rect;
    assert!(name[2] > 260.0, "{name:?}");
    let mut edge = 0.0;
    for key in [
        "phone-session-add-2",
        "phone-session-more-2",
        "phone-session-disclosure-2",
    ] {
        let action = element(&rt, key).rect;
        assert!(action[1] >= name[1] + name[3] - 0.5, "{key}: {action:?}");
        assert!(action[2] >= 44.0 && action[3] >= 44.0);
        assert!(action[0] >= edge);
        edge = action[0] + action[2];
    }
    assert!(edge <= 320.0);
}

#[test]
fn long_names_and_attention_fit_without_displacing_the_pane_column() {
    for width in [320.0, 393.0, 768.0] {
        let (_, mut rt) = detailed();
        rt.set_viewport((width, 852.0), 2.0);
        rt.update(|d, _| d.open_phone_sessions());
        settle_ticks(&mut rt);
        for key in [
            "phone-session-1",
            "phone-session-2",
            "phone-session-pane-@1",
            "phone-session-pane-@2",
            "phone-session-pane-@3",
            "phone-session-pane-@4",
            "phone-session-new",
        ] {
            let e = element(&rt, key);
            assert!(e.rect[2] > 0.0 && e.rect[3] >= 44.0, "{key}: {e:?}");
            assert!(
                e.rect[0] >= 0.0 && e.rect[0] + e.rect[2] <= width + 0.5,
                "{key}: {e:?}"
            );
        }
        let first = element(&rt, "phone-session-pane-@1");
        let next = element(&rt, "phone-session-pane-@2");
        for key in ["phone-session-add-1", "phone-session-more-1"] {
            let action = element(&rt, key);
            assert_eq!(&action.rect[2..], &[44.0, 44.0], "{key}");
            assert_eq!(action.fill.a, 0.0, "{key} does not need a raised face");
        }
        assert_eq!(first.rect[0], next.rect[0]);
        assert_eq!(first.rect[2], next.rect[2]);
        assert!(first.item_selected);
        assert!(!next.item_selected);
        assert!(first.label.unwrap().contains("current pane"));
        let attention = element(&rt, "phone-needs-you-pane-@2").label.unwrap();
        assert_eq!(attention, next.label.unwrap(), "announce the session once");
        let header = element(&rt, "phone-session-1").label.unwrap();
        assert!(
            header.contains("3 panes") && header.contains("1 needs you"),
            "{header}"
        );
        let texts: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(texts.iter().any(|s| s == "Claude · needs you"));
        assert!(texts.iter().any(|s| s == "Codex · working"));
        assert!(!texts.iter().any(|s| s.contains("phux · current")));
    }
}

#[test]
fn search_chrome_stays_fixed_and_the_last_row_clears_the_footer() {
    let (_, mut rt) = fixture();
    let session = SessionId::new(1);
    set_inventory(
        &mut rt,
        &SessionSnapshot::new(session, WindowId::new(1), ResourceId::local(1)).with_sessions(
            (1..=20)
                .map(|n| SessionInfo::new(SessionId::new(n), format!("session {n}")))
                .collect(),
        ),
    );
    rt.set_viewport((320.0, 568.0), 2.0);
    // Nineteen empty sessions are quiet; shown, they make the long list.
    rt.update(|d, _| show_quiet(d));
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    let query = element(&rt, "phone-session-query").rect;
    let connections = element(&rt, "phone-session-connections").rect;
    let dock = element(&rt, "phone-session-new").rect;
    rt.update(|_, tx| {
        tx.scroll_to("phone-session-list", 0.0, 100_000.0);
        tx.instant();
    });
    settle_ticks(&mut rt);
    // Title and search stay put; Connections leads the list and scrolls.
    assert_eq!(element(&rt, "phone-session-query").rect, query);
    assert!(element(&rt, "phone-session-connections").rect[1] < connections[1]);
    assert_eq!(element(&rt, "phone-session-new").rect, dock);
    let last = element(&rt, "phone-session-20");
    assert!(last.visible[3] >= 44.0, "{last:?}");
    assert!(
        last.rect[1] + last.rect[3] <= dock[1],
        "{last:?} vs {dock:?}"
    );
    tap(&mut rt, "phone-session-query", 0.1);
    rt.update(|d, _| {
        d.phone
            .as_mut()
            .unwrap()
            .query
            .replace_text("long name ".repeat(20));
    });
    settle_ticks(&mut rt);
    let create = element(&rt, "phone-session-new");
    assert!(create.visible[3] >= 44.0);
    assert!(create.rect[0] + create.rect[2] <= 320.5);
    let label = element(&rt, "phone-session-new-label").rect;
    assert!(label[0] >= create.rect[0] && label[0] + label[2] <= create.rect[0] + create.rect[2]);
    assert!(create.label.unwrap().contains(&"long name ".repeat(19)));
}

#[test]
fn a_matching_pane_fits_whole_above_the_footer_with_the_search_keyboard_open() {
    let (_, mut rt) = detailed();
    rt.set_viewport((320.0, 568.0), 2.0);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    tap(&mut rt, "phone-session-query", 0.1);
    for c in "review".chars() {
        rt.update(|d, tx| d.soft(&Soft::Char(c), tx));
        settle_ticks(&mut rt);
    }
    rt.update(|_, tx| tx.scroll_to_instant("phone-session-list", 0.0, 100_000.0));
    rt.settle_all();
    settle_ticks(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-session-connections").is_none());
    let list = element(&rt, "phone-session-list").rect;
    let dock = element(&rt, "phone-session-new").rect;
    let pane = element(&rt, "phone-session-pane-@2");
    assert!(
        pane.rect[3] >= 44.0 && pane.visible[3] >= pane.rect[3] - 0.5,
        "{pane:?}"
    );
    assert!(
        pane.rect[1] >= list[1] && pane.rect[1] + pane.rect[3] <= dock[1],
        "{pane:?} vs {dock:?}"
    );
}

#[test]
fn editing_a_filter_resets_the_old_scroll_offset_to_the_first_result() {
    let (_, mut rt) = detailed();
    rt.set_viewport((320.0, 568.0), 2.0);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    tap(&mut rt, "phone-session-query", 0.1);
    rt.update(|_, tx| tx.scroll_to_instant("phone-session-list", 0.0, 150.0));
    settle_ticks(&mut rt);
    rt.update(|d, tx| d.soft(&Soft::Char('p'), tx));
    rt.settle_all();
    settle_ticks(&mut rt);
    let list = element(&rt, "phone-session-list").rect;
    let first = element(&rt, "phone-session-1").rect;
    // The list's top inset, and nothing of the old offset.
    let inset = phux_design::tokens::SPACE.s2;
    assert!(
        first[1] >= list[1] && first[1] - list[1] < inset + 1.0,
        "{first:?} vs {list:?}"
    );
}

#[test]
fn ungrouped_satellite_panes_keep_their_owning_host_visible() {
    let (_, mut rt) = fixture();
    set_inventory(
        &mut rt,
        &SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
            .with_resources(vec![
                ResourceInfo::new(
                    ResourceId::satellite("build-box", 7),
                    WindowId::new(0),
                    80,
                    24,
                )
                .with_title(Some("editor".into())),
            ]),
    );
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    assert!(rt.find("phone-session-pane-build-box/@7").is_some());
    assert!(
        rt.elements()
            .into_iter()
            .any(|e| e.text.as_deref() == Some("build-box"))
    );
}

#[test]
fn connections_names_the_destination_and_keeps_long_context_inside_its_button() {
    for width in [320.0, 393.0] {
        for machine in [
            "Build studio",
            "build-studio-integration-runner",
            "開発コンピュータ",
        ] {
            let (_, mut rt) = fixture();
            rt.set_viewport((width, 568.0), 2.0);
            rt.update(|d, _| {
                d.machines.current = Some(machine.into());
                d.connection.status = phux_client_runtime::control::Status::Closed;
                d.open_phone_sessions();
            });
            settle_ticks(&mut rt);
            let button = element(&rt, "phone-session-connections");
            assert_eq!(
                button.label.as_deref(),
                Some(format!("Connections · {machine} · not connected").as_str())
            );
            assert!(button.rect[2] >= 44.0 && button.visible[3] >= 44.0);
            for key in ["phone-connections-title", "phone-connections-detail"] {
                let child = element(&rt, key);
                assert!(child.rect[0] >= button.rect[0], "{key}: {child:?}");
                assert!(child.rect[0] + child.rect[2] <= button.rect[0] + button.rect[2]);
                assert!(child.rect[1] >= button.rect[1]);
                assert!(child.rect[1] + child.rect[3] <= button.rect[1] + button.rect[3]);
            }
            assert_eq!(
                element(&rt, "phone-connections-title").text.as_deref(),
                Some("Connections")
            );
            assert_eq!(
                element(&rt, "phone-connections-detail").text.as_deref(),
                Some(format!("{machine} · not connected").as_str())
            );
        }
    }
}

#[test]
fn a_slow_reconnect_is_named_reconnecting_on_connections_and_header() {
    let (_, mut rt) = detailed();
    rt.set_viewport((393.0, 568.0), 2.0);
    rt.update(|d, _| {
        d.machines.current = Some("mini".into());
        d.connection.status = phux_client_runtime::control::Status::Connecting;
        d.link.down_for(std::time::Duration::from_secs(2));
    });
    settle_ticks(&mut rt);
    assert!(rt.state.reconnecting());
    assert_eq!(rt.state.link_word(), "reconnecting");
    let header: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("phone-place-"))
        })
        .filter_map(|e| e.text)
        .collect();
    assert!(
        header.iter().any(|t| t.contains("reconnecting")),
        "{header:?}"
    );
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    assert_eq!(
        element(&rt, "phone-connections-detail").text.as_deref(),
        Some("mini · reconnecting")
    );
    assert_eq!(
        element(&rt, "phone-session-connections").label.as_deref(),
        Some("Connections · mini · reconnecting")
    );
}

#[test]
fn large_connections_and_search_scroll_without_covering_the_last_action() {
    for (width, height) in [(320.0, 478.0), (393.0, 759.0)] {
        let (_, mut rt) = detailed();
        rt.set_viewport((width, height), 2.0);
        rt.update(|d, _| {
            d.native = Some(crate::mobile::Platform::test());
            d.machines.current = Some("Build studio".into());
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
            d.open_phone_sessions();
        });
        settle_ticks(&mut rt);
        let connections = element(&rt, "phone-session-connections").rect;
        let list = element(&rt, "phone-session-list").rect;
        let search = element(&rt, "phone-session-query").rect;
        assert!(connections[1] >= list[1]);
        assert!(list[3] >= connections[3], "{list:?} vs {connections:?}");
        rt.update(|_, tx| tx.scroll_to_instant("phone-session-list", 0.0, 100_000.0));
        rt.settle_all();
        settle_ticks(&mut rt);
        assert!(element(&rt, "phone-session-connections").rect[1] < connections[1] - 44.0);
        assert!(element(&rt, "phone-session-query").rect[1] < search[1] - 44.0);
        let new_row = element(&rt, "phone-session-new");
        assert!(
            new_row.radius > 0.0 && new_row.radius < new_row.rect[3] / 2.0,
            "the wrapping action is a card rather than a pill: {new_row:?}"
        );
        assert!(new_row.rect[1] >= list[1], "{new_row:?} vs {list:?}");
        assert!(new_row.rect[1] + new_row.rect[3] <= list[1] + list[3]);
        assert!(new_row.visible[3] >= new_row.rect[3] - 0.5, "{new_row:?}");
        let label = element(&rt, "phone-session-new-label");
        assert!(label.rect[0] >= new_row.rect[0]);
        assert!(label.rect[0] + label.rect[2] <= new_row.rect[0] + new_row.rect[2]);
        assert!(label.rect[1] >= new_row.rect[1]);
        assert!(label.rect[1] + label.rect[3] <= new_row.rect[1] + new_row.rect[3]);
    }
}

#[test]
fn keyboard_reduced_large_search_keeps_the_whole_create_action_reachable() {
    for size in [(320.0, 340.0), (393.0, 480.0)] {
        let (client, mut rt) = detailed();
        rt.set_viewport(size, 2.0);
        rt.update(|d, _| {
            d.native = Some(crate::mobile::Platform::test());
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
            d.open_phone_sessions();
        });
        settle_ticks(&mut rt);
        tap(&mut rt, "phone-session-query", 0.1);
        rt.key(crate::keys::plain(rune::Key::Text("review".into())));
        settle_ticks(&mut rt);
        let editor = element(&rt, "phone-session-query");
        assert!(editor.visible[3] >= editor.rect[3] - 0.5, "{editor:?}");
        rt.update(|_, tx| tx.scroll_to_instant("phone-session-list", 0.0, 100_000.0));
        rt.settle_all();
        settle_ticks(&mut rt);
        let list = element(&rt, "phone-session-list");
        let action = element(&rt, "phone-session-new");
        assert!(
            action.visible[3] >= action.rect[3] - 0.5,
            "complete create action must fit above the keyboard: {action:?} vs {list:?}"
        );
        let label = element(&rt, "phone-session-new-label");
        assert!(label.visible[3] >= label.rect[3] - 0.5, "{label:?}");
        assert!(label.rect[0] >= action.rect[0]);
        assert!(label.rect[0] + label.rect[2] <= action.rect[0] + action.rect[2]);
        assert!(label.rect[1] >= action.rect[1]);
        assert!(label.rect[1] + label.rect[3] <= action.rect[1] + action.rect[3]);
        no_terminal_input(&client);
    }
}
