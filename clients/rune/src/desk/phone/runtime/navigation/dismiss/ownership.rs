//! Host touch ownership survives editing, multiple fingers and interruptions.
use super::*;
use crate::desk::surfaces::Playground;
use phux_protocol::native_agent::{NativeCapabilities, NativeQuestion, NativeView};

fn host(rt: &mut Runtime<Desk>, id: u64, phase: rune::TouchPhase, at: [f32; 2], time: f64) {
    crate::mobile::touch(rt, id, phase, at[0], at[1], time);
}

#[test]
fn question_textboxes_keep_their_drags_in_the_inbox() {
    for kind in ["input", "editor", "form"] {
        let (client, mut rt) = fixture();
        let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        let field = if kind == "form" { "note" } else { "text" };
        let question = NativeQuestion {
            id: "acp-question:editing".into(),
            kind: kind.into(),
            title: "Review note".into(),
            message: String::new(),
            options: vec![],
            questions: vec![],
            fields: serde_json::json!({
                "properties": {"note": {"type": "string", "title": "Note"}}
            }),
        };
        rt.update(|d, tx| {
            d.native = Some(crate::mobile::Platform::test());
            d.connection.topology = client.with_control(|c| c.topology().cloned());
            d.inbox.questions.views.insert(
                terminal.clone(),
                (
                    ResourceId::local(2),
                    NativeView {
                        activation: "editing-turn".into(),
                        backend: "acp".into(),
                        connected: true,
                        capabilities: NativeCapabilities {
                            questions: true.into(),
                            ..Default::default()
                        },
                        turn_id: None,
                        provider_session_id: None,
                        questions: vec![question.clone()],
                    },
                ),
            );
            d.inbox.questions.reconcile();
            d.activities.apply(
                &phux_client_runtime::control::Event::AgentMetadata {
                    terminal_id: terminal.clone(),
                    value: Some(br#"{"name":"Reviewer","state":"blocked"}"#.to_vec()),
                },
                &[],
            );
            d.toggle_inbox();
            tx.instant();
        });
        settle(&mut rt);
        let owner = rt
            .state
            .inbox
            .questions
            .owner(&terminal, &question.id)
            .unwrap()
            .clone();
        let key = owner.field_key(field);
        let from = centre(&rt, &key);
        host(&mut rt, 7, Started, from, 1.0);
        host(&mut rt, 7, Moved, [from[0], from[1] + 40.0], 1.1);
        assert_eq!(shift(&rt), [0.0; 2], "{kind}: editing moved the sheet");
        host(&mut rt, 7, Ended, [from[0], from[1] + 300.0], 1.3);
        settle(&mut rt);
        assert!(rt.state.inbox.open, "{kind}: editing dismissed the Inbox");
        assert!(
            rt.state
                .inbox
                .questions
                .field(&owner, field)
                .unwrap()
                .focused
        );
        no_terminal_input(&client);
    }
}

#[test]
fn a_secondary_finger_cannot_activate_a_row_while_a_page_is_swiped() {
    let (client, mut rt) = fixture();
    detailed_inventory(&mut rt);
    page(&mut rt, Page::Sessions);
    host(&mut rt, 7, Started, [300.0, 500.0], 1.0);
    host(&mut rt, 7, Moved, [260.0, 500.0], 1.1);
    settle(&mut rt);
    assert_eq!(shift(&rt), [-40.0, 0.0]);
    let row = centre(&rt, "phone-session-pane-@3");
    host(&mut rt, 8, Started, row, 1.12);
    host(&mut rt, 8, Ended, row, 1.16);
    settle(&mut rt);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(shift(&rt), [-40.0, 0.0]);
    host(&mut rt, 7, Cancelled, [260.0, 500.0], 1.2);
    settle(&mut rt);
    no_terminal_input(&client);
}

#[test]
fn a_primary_editor_touch_does_not_let_another_finger_swipe_its_page() {
    let (client, mut rt) = fixture();
    detailed_inventory(&mut rt);
    page(&mut rt, Page::Sessions);
    let field = centre(&rt, "phone-session-query");
    host(&mut rt, 7, Started, field, 1.0);
    host(&mut rt, 8, Started, [300.0, 500.0], 1.01);
    host(&mut rt, 8, Moved, [100.0, 500.0], 1.1);
    host(&mut rt, 8, Ended, [100.0, 500.0], 1.2);
    settle(&mut rt);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(shift(&rt), [0.0; 2]);
    host(&mut rt, 7, Ended, field, 1.3);
    settle(&mut rt);
    no_terminal_input(&client);
}

#[test]
fn interruption_retires_pending_and_claimed_dismissals_before_a_new_finger() {
    for reconnect in [false, true] {
        for claimed in [false, true] {
            let (client, mut rt) = fixture();
            detailed_inventory(&mut rt);
            page(&mut rt, Page::Sessions);
            host(&mut rt, 7, Started, [300.0, 500.0], 1.0);
            if claimed {
                host(&mut rt, 7, Moved, [240.0, 500.0], 1.1);
            }
            rt.update(|d, _| {
                if reconnect {
                    assert!(d.reopen_after_reconnect(&client));
                } else {
                    d.phone_interrupted();
                }
            });
            assert_eq!(shift(&rt), [0.0; 2]);
            // A new start must work even if the old finger never lifted.
            host(&mut rt, 8, Started, [300.0, 500.0], 2.0);
            host(&mut rt, 7, Moved, [40.0, 500.0], 2.01);
            host(&mut rt, 7, Ended, [40.0, 500.0], 2.02);
            assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
            assert_eq!(shift(&rt), [0.0; 2]);
            host(&mut rt, 8, Moved, [100.0, 500.0], 2.1);
            host(&mut rt, 8, Ended, [100.0, 500.0], 2.6);
            settle(&mut rt);
            assert_eq!(rt.state.phone_page(), None);
            no_terminal_input(&client);
        }
    }
}

#[test]
fn a_replaced_modal_does_not_inherit_an_old_dismissal() {
    let (client, mut rt) = fixture();
    detailed_inventory(&mut rt);
    page(&mut rt, Page::Sessions);
    host(&mut rt, 7, Started, [300.0, 500.0], 1.0);
    host(&mut rt, 7, Moved, [260.0, 500.0], 1.1);
    rt.update(|d, tx| {
        d.close_phone_navigation();
        d.toggle_inbox();
        tx.instant();
    });
    settle(&mut rt);
    host(&mut rt, 7, Moved, [100.0, 500.0], 1.2);
    host(&mut rt, 7, Ended, [100.0, 500.0], 1.6);
    settle(&mut rt);
    assert!(rt.state.inbox.open);
    assert_eq!(shift(&rt), [0.0; 2], "the replacement sheet is at rest");
    no_terminal_input(&client);
}

#[test]
fn a_settings_theme_excursion_keeps_its_navigation_parent() {
    for accept in [false, true] {
        let (client, mut rt) = fixture();
        detailed_inventory(&mut rt);
        page(&mut rt, Page::Actions);
        tap(&mut rt, "phone-action-Settings", 0.1);
        rt.update(|d, _| d.settings_themes());
        poll(&mut rt);
        assert!(rt.state.palette_open);
        rt.update(|d, tx| {
            if accept {
                d.palette_run(Some(0), tx);
            } else {
                d.close_palette();
            }
        });
        poll(&mut rt);
        assert!(rt.state.settings_open);
        tap(&mut rt, "settings-close", 0.3);
        poll(&mut rt);
        assert_eq!(rt.state.phone_page(), Some(Page::Actions));
        no_terminal_input(&client);
    }
}

#[test]
fn an_interrupted_editor_or_terminal_does_not_hold_the_next_primary_touch() {
    for editor in [false, true] {
        let (client, mut rt) = fixture();
        detailed_inventory(&mut rt);
        settle(&mut rt);
        if editor {
            page(&mut rt, Page::Sessions);
        }
        let key = if editor {
            "phone-session-query"
        } else {
            "pane-@1"
        };
        let from = centre(&rt, key);
        host(&mut rt, 7, Started, from, 1.0);
        assert!(rt.touching());
        rt.update(|d, _| d.phone_interrupted());
        if !editor {
            page(&mut rt, Page::Sessions);
        }
        host(&mut rt, 8, Started, [300.0, 500.0], 2.0);
        host(&mut rt, 8, Moved, [100.0, 500.0], 2.1);
        host(&mut rt, 8, Ended, [100.0, 500.0], 2.6);
        settle(&mut rt);
        assert_eq!(
            rt.state.phone_page(),
            None,
            "new finger after editor={editor}"
        );
        assert!(!rt.touching());
        no_terminal_input(&client);
    }
}

#[test]
fn a_reopened_inbox_or_palette_is_a_new_modal_visit() {
    use crate::desk::phone::dismiss::Away;
    for away in [Away::Inbox, Away::Palette] {
        let (client, mut rt) = fixture();
        detailed_inventory(&mut rt);
        rt.set_system_reduced_motion(true);
        let open = |d: &mut Desk| match away {
            Away::Inbox => d.toggle_inbox(),
            _ => d.toggle_palette(),
        };
        rt.update(|d, tx| {
            open(d);
            tx.instant();
        });
        settle(&mut rt);
        host(&mut rt, 7, Started, [200.0, 180.0], 1.0);
        host(&mut rt, 7, Moved, [200.0, 220.0], 1.1);
        assert_eq!(
            shift(&rt),
            [0.0, 40.0],
            "{away:?}: original gesture claimed"
        );
        rt.update(|d, tx| {
            match away {
                Away::Inbox => d.close_inbox(),
                _ => d.close_palette(),
            }
            open(d);
            tx.instant();
        });
        settle(&mut rt);
        host(&mut rt, 7, Moved, [200.0, 500.0], 1.2);
        host(&mut rt, 7, Ended, [200.0, 500.0], 1.6);
        settle(&mut rt);
        assert_eq!(rt.state.swipe_away(), Some(away));
        assert_eq!(shift(&rt), [0.0; 2]);
        no_terminal_input(&client);
    }
}

#[test]
fn a_new_settings_level_cannot_inherit_the_previous_levels_back_swipe() {
    use crate::desk::settings::Category;
    let (client, mut rt) = fixture();
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.toggle_settings();
        d.settings_category(Category::Appearance);
        tx.instant();
    });
    settle(&mut rt);
    host(&mut rt, 7, Started, [10.0, 400.0], 1.0);
    host(&mut rt, 7, Moved, [50.0, 400.0], 1.1);
    assert_eq!(shift(&rt), [40.0, 0.0]);
    rt.update(|d, tx| {
        d.settings_category(Category::Terminal);
        tx.instant();
    });
    settle(&mut rt);
    host(&mut rt, 7, Moved, [210.0, 400.0], 1.2);
    host(&mut rt, 7, Ended, [210.0, 400.0], 1.6);
    settle(&mut rt);
    assert_eq!(rt.state.settings_ui.category, Some(Category::Terminal));
    assert_eq!(shift(&rt), [0.0; 2]);
    no_terminal_input(&client);
}

#[test]
fn a_settings_scene_excursion_retires_the_old_visits_back_swipe() {
    for scene in [Playground::Galaxy, Playground::Hive] {
        let open = scene.scene().toggle;
        let (client, mut rt) = fixture();
        rt.set_system_reduced_motion(true);
        rt.update(|d, tx| {
            d.toggle_settings();
            d.settings_category(crate::desk::settings::Category::Appearance);
            tx.instant();
        });
        settle(&mut rt);
        host(&mut rt, 7, Started, [10.0, 400.0], 1.0);
        host(&mut rt, 7, Moved, [50.0, 400.0], 1.1);
        assert_eq!(shift(&rt), [40.0, 0.0]);
        rt.update(|d, tx| {
            open(d);
            d.toggle_settings();
            tx.instant();
        });
        settle(&mut rt);
        host(&mut rt, 7, Moved, [210.0, 400.0], 1.2);
        host(&mut rt, 7, Ended, [210.0, 400.0], 1.6);
        settle(&mut rt);
        assert!(rt.state.settings_open);
        assert_eq!(
            rt.state.settings_ui.category,
            Some(crate::desk::settings::Category::Appearance)
        );
        assert_eq!(shift(&rt), [0.0; 2]);
        no_terminal_input(&client);
    }
}

#[test]
fn leaving_hidden_labs_retires_its_levels_back_swipe() {
    use crate::desk::settings::Category;
    let (client, mut rt) = fixture();
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.adopt_labs(true, Default::default(), None);
        d.toggle_settings();
        d.settings_category(Category::Labs);
        tx.instant();
    });
    settle(&mut rt);
    host(&mut rt, 7, Started, [10.0, 400.0], 1.0);
    host(&mut rt, 7, Moved, [50.0, 400.0], 1.1);
    assert_eq!(shift(&rt), [40.0, 0.0]);
    rt.update(|d, tx| {
        d.adopt_labs(false, Default::default(), None);
        tx.instant();
    });
    settle(&mut rt);
    host(&mut rt, 7, Moved, [210.0, 400.0], 1.2);
    host(&mut rt, 7, Ended, [210.0, 400.0], 1.6);
    settle(&mut rt);
    assert_eq!(rt.state.settings_ui.category, Some(Category::Developer));
    assert_eq!(shift(&rt), [0.0; 2]);
    no_terminal_input(&client);
}

#[test]
fn a_retired_pending_touch_cannot_fire_its_hold_timer_on_a_new_visit() {
    for reopen in [false, true] {
        let (client, mut rt) = fixture();
        detailed_inventory(&mut rt);
        page(&mut rt, Page::Sessions);
        let row = centre(&rt, "phone-session-pane-@3");
        host(&mut rt, 7, Started, row, 1.0);
        assert!(rt.touching());
        rt.update(|d, tx| {
            if reopen {
                d.close_phone_navigation();
                d.open_phone_sessions();
            } else {
                d.phone_interrupted();
            }
            tx.instant();
        });
        // The native host's frame boundary, deliberately with no new touch.
        for _ in 0..240 {
            crate::mobile::before_frame(&mut rt);
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
        assert!(rt.state.phone.as_ref().unwrap().menu.is_none());
        assert!(!rt.touching());
        no_terminal_input(&client);
    }
}
