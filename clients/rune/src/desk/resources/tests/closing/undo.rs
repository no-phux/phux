//! A closed tab's undo toast, Undo Close on a server that holds closes,
//! and a renamed tab given its automatic name back.

use super::*;

/// The front reopen toast: its id and words.
pub(super) fn reopen_toast(rt: &Runtime<Desk>) -> Option<(u64, String)> {
    (rt.state.toasts().entries().iter())
        .find(|e| e.options.action.is_some_and(|(label, _)| label == "Undo"))
        .map(|e| (e.id, e.options.text.clone()))
}

/// Where the tab holding `n` stands in the strip.
fn tab_of(rt: &Runtime<Desk>, n: u32) -> Option<usize> {
    let tabs = &rt.state.connection.tabs.list;
    tabs.iter().position(|tab| tab.resources.contains(&id(n)))
}

#[test]
fn closing_a_tab_is_silent_and_reopen_still_works_until_grace_ends() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    assert!(
        rt.state.toasts().is_empty(),
        "closing is not a notification"
    );
    rt.update(|d, tx| {
        d.poll(29.0, tx);
    });
    assert!(rt.state.toasts().is_empty(), "the grace stays silent");
    rt.update(|d, _| d.reopen_closed_tab());
    step(&mut rt);
    assert!(!rt.state.recently_closed(&id(3)));
    assert_eq!(tab_of(&rt, 3), Some(1), "back where it stood");
    assert!(reopen_toast(&rt).is_none());
}

#[test]
fn the_phone_reopen_toast_goes_with_the_grace_even_held_open() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| d.phone = Some(crate::desk::phone::Phone::default()));
    close_second_tab(&client, &mut rt);
    rt.update(|d, _| d.pin_toasts());
    assert!(reopen_toast(&rt).is_some());
    let late = 1.0 + crate::desk::tabs::GRACE + 1.0;
    rt.update(|d, tx| {
        d.poll(late, tx);
    });
    assert!(!rt.state.recently_closed(&id(3)));
    assert!(reopen_toast(&rt).is_none(), "no button to a closed tab");
}

#[test]
fn the_reopen_chord_takes_the_toast_down_too() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    step(&mut rt);
    assert!(reopen_toast(&rt).is_none());
}

/// A hidden-but-running tab still reports; a tab the user closed does not
/// interrupt them while its processes wait out Undo Close's grace.
#[test]
fn live_notes_from_a_closed_tab_stay_quiet_but_open_tabs_still_report() {
    use phux_client_core::note::{Note, NoteLevel};
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    assert!(rt.state.toasts().is_empty());
    for level in [NoteLevel::Info, NoteLevel::Error] {
        let note = Note {
            level,
            title: "Finished".to_owned(),
            body: None,
            at: 1,
            notify: true,
            id: None,
        };
        rt.update(|d, tx| {
            d.apply(
                &client,
                Event::Note {
                    terminal_id: id(3),
                    note: Some(note),
                    live: true,
                },
                tx,
            );
        });
        assert!(rt.state.toasts().is_empty(), "closed tabs do not toast");
    }
    rt.update(|d, tx| {
        d.apply(
            &client,
            Event::Note {
                terminal_id: id(1),
                note: Some(Note {
                    level: NoteLevel::Info,
                    title: "Still running".to_owned(),
                    body: None,
                    at: 2,
                    notify: false,
                    id: None,
                }),
                live: true,
            },
            tx,
        );
    });
    assert_eq!(
        rt.state.toasts().entries().len(),
        1,
        "open tabs still report"
    );
}

/// Quiet successful closes must not hide a failed close's recovery.
#[test]
fn a_disconnected_close_still_reports_failure_and_offers_retry() {
    let (_, mut rt) = two_tabs();
    rt.update(|d, _| {
        d.connection.client = None;
        assert!(!d.request_terminal_close(vec![id(3)]));
    });
    let notice = &rt.state.toasts().front().expect("close failure").options;
    assert_eq!(notice.kind, crate::desk::NoticeKind::Error);
    assert!(notice.text.starts_with("Couldn't close that pane"));
    assert_eq!(notice.action.map(|(label, _)| label), Some("Retry"));
}

/// The arrangement the window sent last.
fn arrangement(client: &Client) -> Option<phux_protocol::wire::frame::ArrangementDoc> {
    sent_commands(client)
        .into_iter()
        .filter_map(|command| match command {
            Command::ArrangementReplace { document, .. } => Some(document),
            _ => None,
        })
        .last()
}

#[test]
fn empty_tab_rename_restores_automatic_title() {
    let (client, mut rt) = two_tabs();
    rt.update(|d, _| d.rename_tab(1));
    assert_eq!(
        rt.state.connection.tabs.rename_field.text, "other",
        "a given name opens in the field"
    );
    outbound(&client);
    rt.update(|d, tx| {
        d.connection.tabs.rename_field = rune::TextEdit::new(String::new());
        d.submit_rename(tx);
    });
    let sent = arrangement(&client).expect("the rename is written");
    // No name on the wire is the server's automatic one, which the strip
    // shows as the pane's name (`Tab::given_name`).
    assert_eq!(sent.groups[1].name, None, "no name of its own");
    assert_eq!(sent.groups.len(), 2, "nothing else changed");
}

/// [`two_tabs`] on a server that holds closes (`UNDO_CLOSE`).
fn two_tabs_held() -> (Arc<Client>, Runtime<Desk>) {
    two_tabs_held_on(false)
}

/// [`two_tabs_held`] in the window, or on a `phone`.
pub(super) fn two_tabs_held_on(phone: bool) -> (Arc<Client>, Runtime<Desk>) {
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("other".to_owned(), id(3));
    arrangement.active = 0;
    let (client, mut rt) = held(&mirrors([ResourceKind::Terminal; 3]), &arrangement, phone);
    rt.update(|d, _| {
        d.settings.tab_bar = phux_config_core::rune::TabBar::Top;
        d.focus_pane(&id(2));
    });
    step(&mut rt);
    (client, rt)
}

/// `records` laid out as `arrangement` on a server that holds closes.
fn held(
    records: &[ResourceRecord],
    arrangement: &ArrangementDoc,
    phone: bool,
) -> (Arc<Client>, Runtime<Desk>) {
    let hello = phux_wire_fixtures::HelloOk::new(
        vec![1; 16],
        phux_protocol::caps::ServerCapabilities::default(),
    )
    .features_ext(phux_protocol::caps::ServerFeatureExtSet::with(&[
        phux_protocol::caps::ServerFeatureExt::Organization,
        phux_protocol::caps::ServerFeatureExt::SlotTabs,
    ]))
    .features_ext2(phux_protocol::caps::ServerFeatureExt2Set::with(&[
        phux_protocol::caps::ServerFeatureExt2::UndoClose,
    ]))
    .build();
    super::super::fixture_from(records, arrangement, phone, hello)
}

/// The Undo Close commands the window sent, with their request ids.
pub(super) fn undo_commands(client: &Client) -> Vec<(u32, Command)> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: command @ (Command::HoldClose { .. } | Command::ReopenClosed { .. }),
            } => Some((request_id, command)),
            _ => None,
        })
        .collect()
}

/// The server keeps a closed tab: the window asks it to hold the tab for
/// the time limit, ends nothing itself, and Cmd+Shift+T asks for it back
/// and shows what the server answers.
#[test]
fn a_held_tab_comes_back_through_the_server() {
    let (client, mut rt) = two_tabs_held();
    close_second_tab(&client, &mut rt);
    let sent = sent_commands(&client);
    assert!(
        sent.contains(&Command::HoldClose {
            ids: vec![id(3)],
            grace_ms: 60_000,
            end_session: false,
        }),
        "{sent:?}"
    );
    assert_eq!(closes(&sent), 0, "nothing ends here");
    assert!(!arranged(&sent), "the server takes it out of the layout");
    assert!(rt.state.recently_closed(&id(3)));
    assert!(rt.state.toasts().is_empty(), "held closes are silent too");

    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    let [(request_id, reopen)] = undo_commands(&client).try_into().expect("one reopen");
    assert_eq!(reopen, Command::ReopenClosed { ids: vec![id(3)] });
    assert!(!rt.state.recently_closed(&id(3)));
    assert!(reopen_toast(&rt).is_none());
    let result = CommandResult::OkWith(CommandValue::ResourceId(id(3)));
    client
        .feed(FrameKind::CommandResult { request_id, result })
        .unwrap();
    step(&mut rt);
    assert_eq!(focus(&rt), Some(id(3)), "shown once back");
}

/// A pane closed out of a split is held on its own, and its time limit
/// passing ends nothing here: the server frees it.
#[test]
fn a_held_pane_waits_on_the_server_not_the_window() {
    let (client, mut rt) = two_tabs_held();
    outbound(&client);
    rt.update(|d, _| d.close_resource(id(1)));
    let sent = sent_commands(&client);
    assert!(sent.contains(&Command::HoldClose {
        ids: vec![id(1)],
        grace_ms: 60_000,
        end_session: false,
    }));
    rt.update(|d, tx| {
        d.poll(1.0 + 61.0, tx);
    });
    assert_eq!(closes(&sent_commands(&client)), 0);
    assert!(!rt.state.recently_closed(&id(1)), "no longer offered");

    // Nothing waits here: Cmd+Shift+T asks for the server's newest.
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::ReopenClosedTab, tx));
    let sent = undo_commands(&client);
    assert_eq!(
        sent.last().map(|(_, c)| c),
        Some(&Command::ReopenClosed { ids: vec![] })
    );
}

/// With Closing last tab set to Close session, closing the last tab holds
/// the whole session, which this window then lists nowhere.
#[test]
fn closing_the_last_tab_can_hold_the_session() {
    let (client, mut rt) = two_tabs_held();
    rt.update(|d, _| d.set_keeps_empty_sessions(false));
    close_second_tab(&client, &mut rt);
    rt.update(|d, _| d.select_tab(0));
    step(&mut rt);
    outbound(&client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    let sent = undo_commands(&client);
    let held = sent.iter().find_map(|(_, c)| match c {
        Command::HoldClose {
            ids, end_session, ..
        } => Some((ids.len(), *end_session)),
        _ => None,
    });
    assert_eq!(held, Some((3, true)), "{sent:?}");
    super::ending::answer_end(&client, &mut rt, &sent, &CommandResult::Ok);
    let topology = rt.state.connection.topology.as_ref().unwrap();
    assert!(topology.sessions.is_empty(), "the held session is unlisted");
}

/// Undo stays offered for the whole time limit Settings sets, which the
/// server holds the close for: in the window past a tip's 30 s, and on a
/// phone past a glance (phux-kw8z8.27).
#[test]
fn undo_is_offered_for_the_whole_time_limit() -> Result<(), String> {
    for phone in [false, true] {
        let (client, mut rt) = two_tabs_held_on(phone);
        rt.update(|d, _| d.set_undo_close_secs(120));
        close_second_tab(&client, &mut rt);
        rt.update(|d, tx| {
            d.poll(1.0 + 110.0, tx);
        });
        if phone {
            let (toast, _) = reopen_toast(&rt).ok_or("phone Undo gone early")?;
            rt.update(|d, _| d.take_offer_of(toast));
        } else {
            assert!(rt.state.toasts().is_empty());
            rt.update(|d, _| d.reopen_closed_tab());
        }
        let reopened = undo_commands(&client).into_iter().map(|(_, c)| c);
        let want = Command::ReopenClosed { ids: vec![id(3)] };
        if !reopened.into_iter().any(|c| c == want) {
            return Err(format!("phone {phone}: Undo asked for nothing"));
        }

        let (client, mut rt) = two_tabs_held_on(phone);
        close_second_tab(&client, &mut rt);
        rt.update(|d, tx| {
            d.poll(1.0 + 61.0, tx);
        });
        if reopen_toast(&rt).is_some() {
            return Err(format!("phone {phone}: Undo outlived the 60 s hold"));
        }
    }
    Ok(())
}

/// Closing a phone session's last tab leaves nothing on screen: the held
/// panes still run on the server, for Undo, but are never shown again by
/// themselves while they wait (phux-kw8z8.32).
#[test]
fn a_phone_shows_no_held_pane_once_the_last_tab_closes() -> Result<(), String> {
    let (client, mut rt) = two_tabs_held_on(true);
    close_second_tab(&client, &mut rt);
    rt.update(|d, _| d.select_tab(0));
    step(&mut rt);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    for _ in 0..3 {
        step(&mut rt);
    }
    if !rt.state.recently_closed(&id(1)) {
        return Err("the last tab was not held".to_owned());
    }
    if let Some(shown) = focus(&rt) {
        return Err(format!("{shown} is still on screen"));
    }
    reopen_toast(&rt).ok_or("no Undo")?;
    Ok(())
}

/// The rendered Close Session confirmation agrees with `Desk::hold_session`
/// on both desktop and phone: it mentions Undo when the session will be held,
/// respects the configured time limit, and warns that everything ends when
/// Undo is turned off (phux-h92ch).
#[test]
fn close_session_confirmation_matches_undo_behavior() -> Result<(), String> {
    let texts = |rt: &Runtime<Desk>| -> Vec<String> {
        rt.elements()
            .iter()
            .filter_map(|e| e.text.clone())
            .collect()
    };
    for phone in [false, true] {
        let (client, mut rt) = two_tabs_held_on(phone);
        rt.update(|d, _| d.close_session());
        step(&mut rt);
        let default_texts = texts(&rt);
        let minute = "Its programs keep running for a minute, so you can undo this.";
        if !default_texts.iter().any(|t| t == minute) {
            return Err(format!(
                "phone {phone}: missing undo copy: {default_texts:?}"
            ));
        }

        rt.update(|d, _| d.set_undo_close_secs(0));
        step(&mut rt);
        let off_texts = texts(&rt);
        if !off_texts
            .iter()
            .any(|t| t == "Everything running in it ends.")
        {
            return Err(format!(
                "phone {phone}: expected ends copy when Undo is off: {off_texts:?}"
            ));
        }

        rt.update(|d, _| d.set_undo_close_secs(120));
        step(&mut rt);
        let two_min = "Its programs keep running for 2 minutes, so you can undo this.";
        if !texts(&rt).iter().any(|t| t == two_min) {
            return Err(format!("phone {phone}: expected 2-minute undo copy"));
        }

        outbound(&client);
        rt.update(|d, _| d.confirm_pending());
        step(&mut rt);
        let sent = undo_commands(&client);
        let held = sent.iter().any(|(_, c)| {
            matches!(
                c,
                Command::HoldClose {
                    grace_ms: 120_000,
                    end_session: true,
                    ..
                }
            )
        });
        if !held {
            return Err(format!(
                "phone {phone}: confirming did not hold the session"
            ));
        }
        super::ending::answer_end(&client, &mut rt, &sent, &CommandResult::Ok);
        assert_eq!(
            reopen_toast(&rt).is_some(),
            phone,
            "only phone closes toast"
        );
    }
    Ok(())
}

/// Cmd+W on a session's only pane closes it (Keep session, the default):
/// the server holds it for Undo, and the window says the session is empty,
/// with New tab, rather than "Opening…" until the time limit ends.
#[test]
fn cmd_w_on_a_sessions_only_pane_takes_it_off_screen() -> Result<(), String> {
    let hello = phux_wire_fixtures::HelloOk::new(
        vec![1; 16],
        phux_protocol::caps::ServerCapabilities::default(),
    )
    .features_ext(phux_protocol::caps::ServerFeatureExtSet::with(&[
        phux_protocol::caps::ServerFeatureExt::Organization,
    ]))
    .features_ext2(phux_protocol::caps::ServerFeatureExt2Set::with(&[
        phux_protocol::caps::ServerFeatureExt2::UndoClose,
    ]))
    .build();
    let records = mirrors([ResourceKind::Terminal; 1]);
    let one = doc(LayoutNode::Leaf(id(1)));
    let (client, mut rt) = super::super::fixture_from(&records, &one, false, hello);
    if focus(&rt) != Some(id(1)) {
        return Err(format!("{:?} shown at the start", focus(&rt)));
    }
    outbound(&client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTerminal, tx));
    for _ in 0..3 {
        step(&mut rt);
    }
    let sent = sent_commands(&client);
    if !rt.state.recently_closed(&id(1)) {
        return Err(format!("the pane was not held: {sent:?}"));
    }
    if let Some(shown) = focus(&rt) {
        return Err(format!("{shown} is still on screen"));
    }
    let standing = rt.state.standing();
    if standing != crate::desk::link::Standing::NoTerminals {
        return Err(format!("the empty session reads {standing:?}"));
    }
    Ok(())
}

mod last_tab;
