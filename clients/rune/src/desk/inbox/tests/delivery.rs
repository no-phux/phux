use super::*;
use rune::Runtime;

const DRAFT: &str = "Run the checks";

fn fixture() -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.state.connection.topology = client.topology();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.update(|d, _| {
        d.activities.apply(
            &Event::AgentAsked {
                terminal_id: terminal,
                question_id: "first".into(),
                text: "Run checks?".into(),
                suggestions: vec![],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
        d.toggle_inbox();
        d.inbox.reply.insert(DRAFT);
    });
    rt.frame(0.0);
    (client, rt)
}

fn pending(rt: &mut Runtime<Desk>, answer: &str) -> u64 {
    let ItemKey::Terminal(terminal, Some(question)) = rt.state.inbox.picked.clone().unwrap() else {
        panic!("question")
    };
    rt.update(|d, _| d.answer(&terminal, &question, answer));
    assert_eq!(rt.state.inbox.answers.len(), 1);
    *rt.state.inbox.answers.keys().next().unwrap()
}

#[test]
fn android_sends_a_held_answer_when_hidden_but_not_under_a_dialog() {
    let (client, mut rt) = fixture();
    let mut desk = std::mem::replace(&mut rt.state, crate::test_support::window());
    let target = phux_client_runtime::Target::uds("/nonexistent");
    let host = crate::mobile::HostKind::Rune;
    desk.native = Some(crate::mobile::Platform::new(target, host));
    desk.file.answer_hold_ms = Some(1500);
    let ItemKey::Terminal(terminal, Some(question)) = desk.inbox.picked.clone().unwrap() else {
        panic!("question")
    };
    let mut rt = crate::handset::tests::hosted(desk);
    let _ = client.take_outbound();
    rt.update(|d, _| d.answer(&terminal, &question, DRAFT));
    rt.window_focus(false);
    assert!(rt.state.inbox.held.is_some(), "a dialog leaves it to Undo");
    assert!(rt.state.inbox.answers.is_empty());
    rt.window_focus(true);

    crate::handset::tests::hide(&mut rt);
    assert!(
        rt.state.inbox.held.is_none(),
        "not left to an app Android ends"
    );
    assert_eq!(rt.state.inbox.answers.len(), 1, "it went to the agent");
}

fn delivered(client: &Client, rt: &mut Runtime<Desk>, delivery_id: u64) {
    rt.update(|d, _| {
        d.inbox_event(
            client,
            &Event::InputDelivery {
                delivery_id,
                outcome: DeliveryOutcome::Delivered,
                code: None,
                message: String::new(),
            },
        );
    });
}

#[test]
fn a_suggestion_does_not_own_a_different_typed_draft() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, "Wait");
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn an_old_receipt_cannot_clear_identical_text_in_a_reopened_editor() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, _| {
        d.close_inbox();
        d.toggle_inbox();
        d.inbox.reply.insert(DRAFT);
    });
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn revising_a_question_under_the_same_id_preserves_the_current_draft() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.update(|d, _| {
        d.activities.apply(
            &Event::AgentAsked {
                terminal_id: terminal,
                question_id: "first".into(),
                text: "Run the newly added destructive checks?".into(),
                suggestions: vec![],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
    });
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn even_identical_text_after_an_edit_is_not_the_submitted_model() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, _| {
        d.inbox.reply.insert("!");
        d.inbox.reply.key(&crate::keys::plain(Key::Backspace), None);
    });
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn a_machine_switch_retires_old_answer_receipts() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, _| d.replace_connection(crate::desk::link::Replacement::Machine));
    delivered(&client, &mut rt, id);
    assert!(rt.state.inbox.reply.text.is_empty());
    assert!(rt.state.inbox.answers.is_empty());
    assert!(rt.state.notice.is_none());
}

#[test]
fn inline_answers_for_another_terminal_do_not_own_the_selected_draft() {
    let (client, mut rt) = fixture();
    let terminal = ResourceId::local(99);
    rt.update(|d, _| d.answer(&terminal, "other", "yes"));
    let id = *rt.state.inbox.answers.keys().next().unwrap();
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn returning_to_a_row_with_identical_text_starts_a_new_draft() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, tx| {
        d.inbox.approvals.push(Approval {
            id: "0123456789abcdef0123456789abcdef".into(),
            requester: phux_client_runtime::approvals::Requester {
                client: 7,
                credential_id: None,
                client_name: None,
            },
            method: "SIGNAL_TERMINAL".into(),
            signal: Some("TERM".into()),
            subjects: vec!["terminal:worker".into()],
            credential: None,
            requested_at_ms: 0,
            expires_at_ms: u64::MAX,
        });
        assert!(matches!(d.inbox_items()[0], Item::Approval(_)));
        d.pick_item(0, tx);
        d.pick_item(1, tx);
        d.inbox.reply.insert(DRAFT);
    });
    delivered(&client, &mut rt, id);
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
}

#[test]
fn a_successful_manual_retry_replaces_the_previous_failure_feedback() {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, _| {
        d.inbox_event(
            &client,
            &Event::InputDelivery {
                delivery_id: id,
                outcome: DeliveryOutcome::Refused,
                code: None,
                message: "Try again after reading the pane.".into(),
            },
        );
    });
    assert!(crate::test_support::notice(&rt.state).starts_with("Answer not sent"));
    assert_eq!(rt.state.inbox.reply.text, DRAFT);
    let retry = pending(&mut rt, DRAFT);
    delivered(&client, &mut rt, retry);
    assert_eq!(crate::test_support::notice(&rt.state), "Answer sent.");
    assert!(rt.state.inbox.reply.text.is_empty());
}

#[test]
fn a_reply_from_a_notification_answers_where_the_question_is() {
    let (_client, mut rt) = fixture();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    // Out of sight, so the question raises its alert.
    rt.update(|d, _| d.focused = false);
    rt.update(|d, _| {
        d.sync_alerts();
    });
    let before = crate::alerts::BROUGHT.get();
    rt.update(|d, _| {
        d.inbox.alerts.deliver(rune_notify::Click {
            id: format!("{terminal}:ask:first"),
            info: vec![
                ("rune.action".into(), "reply".into()),
                ("rune.input.reply".into(), "yes".into()),
            ],
        });
        d.sync_alerts();
    });
    assert!(
        rt.state.answering(&terminal),
        "the answer went to the terminal that asked"
    );
    assert_eq!(
        crate::alerts::BROUGHT.get(),
        before,
        "answering from the notification leaves the window where it is"
    );
}

#[test]
fn a_bell_in_view_lights_its_pane_and_one_out_of_view_does_not() {
    let (client, mut rt) = fixture();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.update(|d, tx| {
        d.focused = true;
        // This delivery fixture starts in the reply sheet, not the pane.
        assert!(d.inbox.open);
        d.apply(
            &client,
            Event::Bell {
                terminal_id: terminal.clone(),
            },
            tx,
        );
        assert!(!d.inbox.alerts.bell.lit(&terminal));
        d.close_inbox();
        assert!(d.visible_panes().contains(&terminal));
        let bell = Event::Bell {
            terminal_id: terminal.clone(),
        };
        assert!(d.apply(&client, bell, tx));
    });
    assert!(rt.state.inbox.alerts.bell.lit(&terminal));
    rt.update(|d, _| {
        d.clock += crate::alerts::bell::FLASH_SECS;
        d.sync_alerts();
    });
    assert!(!rt.state.inbox.alerts.bell.lit(&terminal));
    // In a window in the background, the bell is the inbox's.
    rt.update(|d, tx| {
        d.focused = false;
        let bell = Event::Bell {
            terminal_id: terminal.clone(),
        };
        d.apply(&client, bell, tx);
    });
    assert!(!rt.state.inbox.alerts.bell.lit(&terminal));
}

/// The runtime's "question was closed" refusal reads as plain words that fit
/// a collapsed toast's one line (phux-kw8z8.12).
#[test]
fn an_answer_to_a_finished_program_says_so_plainly() -> Result<(), String> {
    let (client, mut rt) = fixture();
    let id = pending(&mut rt, DRAFT);
    rt.update(|d, _| {
        d.inbox_event(
            &client,
            &Event::InputDelivery {
                delivery_id: id,
                outcome: DeliveryOutcome::Refused,
                code: None,
                message: phux_client_core::ask::QUESTION_CLOSED.into(),
            },
        );
    });
    let said = crate::test_support::notice(&rt.state);
    if said != "Answer not sent: the program that asked has finished" {
        return Err(format!("plain words: {said}"));
    }
    Ok(())
}
