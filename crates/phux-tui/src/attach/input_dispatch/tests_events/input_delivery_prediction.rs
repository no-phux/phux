// ---- acknowledged input --------------------------------------------------------------

fn journal() -> std::cell::RefCell<InputReplayJournal> {
    let journal = std::cell::RefCell::new(InputReplayJournal::new());
    assert!(
        journal
            .borrow_mut()
            .begin_connection(Some(&[0xAB; 16]), true)
            .is_empty()
    );
    journal
}

fn apply_input_events(frame: &FrameKind) -> (u32, &[InputEvent]) {
    match frame {
        FrameKind::Command {
            request_id,
            command: Command::ApplyInput { events, .. },
        } => (*request_id, events),
        other => panic!("expected APPLY_INPUT, got {other:?}"),
    }
}

async fn question_with_pending_input(
    journal: &std::cell::RefCell<InputReplayJournal>,
    busy: u32,
) -> Result<Env<'_>, &'static str> {
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};

    let mut env = two_pane_env(&[(tid(1), b""), (tid(2), b"")], (8, 16));
    env.journal = Some(journal);
    env.fx.workspace.groups[0].state.focus = Some(tid(busy));
    let sent = env
        .dispatch(vec![InputEvent::Paste(PasteEvent {
            trust: PasteTrust::Trusted,
            data: b"prior".to_vec(),
        })])
        .await;
    assert!(matches!(sent.frames.as_slice(), [FrameKind::Command {
        command: Command::ApplyInput { terminal_id, .. }, ..
    }] if *terminal_id == tid(busy)));
    env.fx.workspace.groups[0].state.focus = Some(tid(1));
    let slot = env.panes.get_mut(&tid(1)).ok_or("missing pane")?;
    slot.attention = true;
    slot.ask = Some(phux_client_core::ask::AskMarker {
        id: "q1".into(),
        question: "Deploy?".into(),
        suggestions: vec!["Yes".into()],
    });
    Ok(env)
}

async fn commit_question_row(env: &mut Env<'_>, dismiss: bool) -> Sent {
    env.fx.run_in(&bare_action("next-attention"), &env.panes);
    let mut keys = Vec::new();
    if dismiss {
        keys.push(press(PhysicalKey::ArrowDown, None));
    }
    keys.push(press(PhysicalKey::Enter, None));
    env.dispatch(keys).await
}

fn assert_withdrawn(sent: &Sent) {
    assert!(matches!(sent.frames.last(), Some(FrameKind::Command {
        command: Command::ReportAsked { terminal_id, id, question, .. }, ..
    }) if *terminal_id == tid(1) && id == "q1" && question.is_empty()));
}

async fn assert_answer_blocked(env: &mut Env<'_>, reason: &str) {
    let sent = commit_question_row(env, false).await;
    assert!(
        sent.frames.is_empty(),
        "unexpected reply: {:?}",
        sent.frames
    );
    assert!(env.panes[&tid(1)].ask.is_some());
    let notice = env.fx.rename_notice.take().unwrap_or_default();
    assert!(notice.contains(reason), "{notice}");
}

#[tokio::test]
async fn answer_rows_respect_pending_and_unknown_input_on_their_pane() -> Result<(), &'static str> {
    let journal = journal();
    let mut env = Box::pin(question_with_pending_input(&journal, 1)).await?;
    assert_answer_blocked(&mut env, "wait for earlier pane input").await;
    let reports = journal
        .borrow_mut()
        .begin_connection(Some(&[0xCD; 16]), true);
    assert_eq!(reports[0].disposition, ReplayDisposition::Unknown);
    assert_answer_blocked(&mut env, "check the pane").await;
    assert!(journal.borrow_mut().clear_delivery_fence(&tid(1)));
    let sent = commit_question_row(&mut env, false).await;
    assert_eq!(typed(&sent), ["Yes", "Enter"]);
    assert_withdrawn(&sent);
    assert!(env.panes[&tid(1)].ask.is_none());
    Ok(())
}

#[tokio::test]
async fn pending_input_allows_dismissal_and_answers_elsewhere() -> Result<(), &'static str> {
    for (busy, dismiss) in [(1, true), (2, false)] {
        let journal = journal();
        let mut env = Box::pin(question_with_pending_input(&journal, busy)).await?;
        let sent = commit_question_row(&mut env, dismiss).await;
        if dismiss {
            assert_eq!(sent.frames.len(), 1);
        } else {
            assert_eq!(typed(&sent), ["Yes", "Enter"]);
        }
        assert_withdrawn(&sent);
        assert!(journal.borrow().must_order_after(&tid(busy)));
    }
    Ok(())
}

/// Pastes and the Enter after them go out one `APPLY_INPUT` at a time in
/// terminal order; an oversized paste is refused visibly.
#[tokio::test]
async fn dispatch_queues_paste_then_paste_then_enter_in_terminal_order() {
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};
    let journal = journal();
    let paste = |data: &[u8]| {
        InputEvent::Paste(PasteEvent {
            trust: PasteTrust::Trusted,
            data: data.to_vec(),
        })
    };
    let mut env = two_pane_env(&[], (8, 16));
    env.journal = Some(&journal);
    let sent = env
        .dispatch(vec![
            paste(b"A"),
            paste(b"B"),
            paste(&vec![b'x'; 70 * 1024]),
            press(PhysicalKey::Enter, None),
        ])
        .await;
    assert_eq!(sent.frames.len(), 1, "only A is sent before its reply");
    let overflow = journal.borrow_mut().take_reports();
    assert_eq!(overflow.len(), 1);
    assert_eq!(overflow[0].disposition, ReplayDisposition::Refused);
    let (mut request, events) = apply_input_events(&sent.frames[0]);
    assert!(matches!(events[0], InputEvent::Paste(_)));
    for (next_id, is_paste) in [(50, true), (60, false)] {
        journal
            .borrow_mut()
            .resolve(request, &phux_protocol::wire::frame::CommandResult::Ok)
            .expect("resolve");
        let (_, frames) = journal.borrow_mut().next_frames(&mut { next_id });
        assert_eq!(frames.len(), 1);
        let (id, events) = apply_input_events(&frames[0]);
        assert_eq!(matches!(events[0], InputEvent::Paste(_)), is_paste);
        request = id;
    }
}

/// The real DEC2004 parser preserves non-UTF8 clipboard bytes. Oversized
/// local, satellite and old-peer fallback each send one unchanged raw frame.
#[tokio::test]
async fn user_paste_raw_fallback_is_atomic_and_byte_preserving() {
    for (target, active, size) in [
        (tid(1), true, 70 * 1024),
        (ResourceId::satellite("edge", 7), true, 16),
        (tid(1), false, 16),
    ] {
        let journal = journal();
        if !active {
            assert!(journal.borrow_mut().begin_connection(Some(&[0xAB; 16]), false).is_empty());
        }
        let mut bytes = vec![b'x'; size];
        bytes[..4].copy_from_slice(&[0xff, 0, 0xfe, b'x']);
        let mut parser = crate::attach::input::StdinParser::new();
        let mut events = parser.feed(b"\x1b[200~");
        events.extend(parser.feed(&bytes));
        events.extend(parser.feed(b"\x1b[201~"));
        assert_eq!(events.len(), 1);
        let paste = events.pop().expect("DEC2004 paste");
        let expected = paste.clone().into_frame(target.clone());
        let mut env = Env::new(fx(crate::layout::ArrangementDoc::single(target.clone())));
        env.focused = Some(target);
        env.journal = Some(&journal);
        let sent = env.dispatch(vec![paste]).await;
        assert_eq!(sent.frames, vec![expected]);
        assert!(journal.borrow_mut().take_reports().is_empty());
        assert!(journal.borrow_mut().next_frames(&mut 900).1.is_empty());
    }
}

/// Only the unresolved paste window receipts keys. Arbitrary bytes stay in
/// their original acknowledged operation; after settlement keys go raw again.
#[tokio::test]
async fn arbitrary_byte_user_paste_orders_keys_only_until_its_receipt() {
    let journal = journal();
    let mut env = Env::new(CtxFixture::default());
    env.journal = Some(&journal);
    let key = press(PhysicalKey::A, Some("a"));
    let sent = env.dispatch(vec![key.clone()]).await;
    assert_eq!(sent.frames, vec![key.clone().into_frame(tid(1))]);
    let mut parser = crate::attach::input::StdinParser::new();
    let mut events = parser.feed(b"\x1b[200~\xff\0\xfe\x1b[201~");
    let original = events[0].clone();
    events.push(press(PhysicalKey::Enter, None));
    let sent = env.dispatch(events).await;
    assert_eq!(sent.frames.len(), 1);
    let (request, events) = apply_input_events(&sent.frames[0]);
    assert_eq!(events, &[original]);
    journal.borrow_mut().resolve(request, &phux_protocol::wire::frame::CommandResult::Ok).expect("paste receipt");
    let (_, frames) = journal.borrow_mut().next_frames(&mut 900);
    assert_eq!(frames.len(), 1);
    let (request, events) = apply_input_events(&frames[0]);
    assert!(matches!(events, [InputEvent::Key(key)] if key.key == PhysicalKey::Enter));
    journal.borrow_mut().resolve(request, &phux_protocol::wire::frame::CommandResult::Ok).expect("ordered key receipt");
    let sent = env.dispatch(vec![key.clone()]).await;
    assert_eq!(sent.frames, vec![key.into_frame(tid(1))]);
}

#[tokio::test]
async fn large_raw_fallback_cannot_cross_an_unknown_delivery_fence() {
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};
    use phux_protocol::wire::frame::{CommandResult, ErrorCode};
    let journal = journal();
    let mut env = Env::new(CtxFixture::default());
    env.journal = Some(&journal);
    let paste = |data| InputEvent::Paste(PasteEvent { trust: PasteTrust::Trusted, data });
    let sent = env.dispatch(vec![paste(b"first".to_vec())]).await;
    let (request, _) = apply_input_events(&sent.frames[0]);
    let report = journal.borrow_mut().resolve(request, &CommandResult::Error {
        code: ErrorCode::InputDeliveryUnknown,
        message: "receipt was unreadable".to_owned(),
    }).expect("unknown receipt");
    assert_eq!(report.disposition, ReplayDisposition::Unknown);
    let sent = env.dispatch(vec![paste(vec![0xff; 70 * 1024])]).await;
    assert!(sent.frames.is_empty());
    let reports = journal.borrow_mut().take_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].disposition, ReplayDisposition::Refused);
    assert!(journal.borrow().delivery_fenced(&tid(1)));
}

/// A failed send leaves the frame it failed on uncertain and rolls the
/// never-handed-over rest back to refused.
#[tokio::test]
async fn replay_send_failure_rolls_back_frames_not_handed_to_the_connection() {
    use crate::attach::input_replay::mint_input_operation_id;
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};
    let journal = journal();
    for terminal in 1..=3 {
        let data = terminal.to_string().into_bytes();
        journal
            .borrow_mut()
            .submit(
                mint_input_operation_id(),
                tid(terminal),
                vec![InputEvent::Paste(PasteEvent {
                    trust: PasteTrust::Trusted,
                    data,
                })],
            )
            .expect("queue independent terminal");
    }
    let (_, frames) = journal.borrow_mut().next_frames(&mut 1);
    assert_eq!(frames.len(), 3);
    let (stream, peer) = tokio::net::UnixStream::pair().expect("uds pair");
    drop(peer);
    let mut conn = crate::attach::connection::Connection::from_stream(stream);
    send_replay_frames(&mut conn, &journal, &frames)
        .await
        .expect_err("A send fails");
    let dispositions: Vec<_> = journal
        .borrow_mut()
        .drain_unresolved("the connection send failed")
        .iter()
        .map(|report| report.disposition)
        .collect();
    assert_eq!(
        dispositions,
        [
            ReplayDisposition::Unknown,
            ReplayDisposition::Refused,
            ReplayDisposition::Refused
        ]
    );
}

// ---- set-pane ---------------------------------------------------------------------

/// `set-pane mouse` accepts on/off/toggle and booleans; a missing or unknown
/// value, or no focused pane, bells.
#[test]
fn set_pane_mouse_updates_the_opt_out() {
    let mut f = fx(crate::layout::ArrangementDoc::single(tid(1)));
    let set = |value: toml::Value| act("set-pane", &[("mouse", value)]);
    for (value, opted_out) in [
        ("off".into(), true),
        ("on".into(), false),
        ("toggle".into(), true),
        ("toggle".into(), false),
        (false.into(), true),
        (true.into(), false),
    ] {
        let effects = f.run(&set(value));
        assert!(!effects.bell);
        assert_eq!(f.mouse_optout.contains(&tid(1)), opted_out);
    }
    assert!(f.run(&bare_action("set-pane")).bell);
    assert!(f.run(&set("sideways".into())).bell);
    assert!(f.mouse_optout.is_empty());

    let mut f = fx(crate::layout::ArrangementDoc::default());
    assert!(f.run(&set("off".into())).bell);
    assert!(f.mouse_optout.is_empty());
}

// ---- predictive echo alt-screen gate --------------------------------------------------

/// The gate reads DEC private modes: main screen predicts; `?1049h` and the
/// legacy `?1047h` are app mode; `?1049l` returns to the main screen.
#[test]
fn alt_screen_gate_tracks_dec_private_modes() {
    let terminal = |vt: &[u8]| {
        let mut terminal = libghostty_vt::Terminal::new(80, 24).expect("terminal");
        terminal
            .set_scrollback_max_lines(Some(100))
            .expect("terminal");
        terminal.vt_write(vt);
        terminal
    };
    for (vt, alt) in [
        (&b""[..], false),
        (b"\x1b[?1049h", true),
        (b"\x1b[?1049h\x1b[?1049l", false),
        (b"\x1b[?1047h", true),
    ] {
        assert_eq!(terminal_in_alt_screen(&terminal(vt)), alt, "{vt:?}");
    }
}

/// Through the real dispatch path a printable key queues one prediction in
/// both screens; on the primary screen it displays at once, in an alt-screen
/// app it stays hidden until an echo confirms.
#[tokio::test]
async fn dispatch_predicts_but_gates_display_in_alt_screen_apps() {
    for alt_screen in [false, true] {
        let vt: &[u8] = if alt_screen { b"\x1b[?1049h" } else { b"" };
        let mut env = Env::new(CtxFixture::default()).published(&[(&tid(1), 80, 24, vt)]);
        env.predict = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        env.dispatch(vec![press(PhysicalKey::A, Some("a"))]).await;
        assert_eq!(env.predict.pending_len(), 1);
        assert_eq!(env.predict.should_display(predict_now_ms()), !alt_screen);
        if alt_screen {
            assert!(!env.predict.echo_confirmed());
        }
    }
}
