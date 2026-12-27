//! A surface whose producer declared a control class takes pane input,
//! and trades clipboards with its host (Cmd+V, Cmd+C).

use super::*;

fn controlled_fixture() -> (Arc<Client>, Runtime<Desk>) {
    use phux_protocol::wire::frame::ControlClass;
    let (client, mut rt) = fixture(
        &[record(1, ResourceKind::PixelSurface)],
        &doc(LayoutNode::Leaf(id(1))),
    );
    publish(&client, 1, ResourceKind::PixelSurface, PNG);
    step(&mut rt);
    let Body::Surface(image) = &rt.state.connection.resources.entries[&id(1)].body else {
        panic!("decoding the surface");
    };
    assert_eq!(image.wait(), Ok([4, 2]));
    step(&mut rt);
    assert_eq!(
        rt.state.document_input_frame(&id(1)),
        None,
        "no control class"
    );
    // The producer declared `page`, as a page mirror does.
    let request = client
        .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
        .unwrap();
    outbound(&client);
    let surface = ResourceInfo::new(id(1), WindowId::new(1), 0, 0)
        .with_kind(ResourceKind::PixelSurface)
        .with_session(Some(SessionId::new(1)))
        .with_control(Some(ControlClass::Page));
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session())),
        ])
        .with_resources(vec![surface]);
    crate::wire_fixture::answer(&client, request, CommandValue::State(snapshot));
    step(&mut rt);
    assert_eq!(rt.state.document_input_frame(&id(1)), Some([4, 2]));
    (client, rt)
}

/// Clicks, a drag, two keys, then copy and paste as the platform binds them.
fn press_type_copy_and_paste(rt: &mut Runtime<Desk>) {
    // 4x2 contain-fit in 400x100 is 200x100 from x = 100.
    rt.update(|d, _| {
        d.document_press(&id(1), [250.0, 75.0, 400.0, 100.0]);
        d.document_press(&id(1), [50.0, 50.0, 400.0, 100.0]);
        // A press that barely moves is a click; one that moves is a drag.
        d.document_release(&id(1), [250.0, 75.0], [252.0, 77.0], [400.0, 100.0]);
        d.document_release(&id(1), [110.0, 10.0], [290.0, 90.0], [400.0, 100.0]);
    });
    for (key, mods) in [
        (Key::Text("h".into()), Mods::default()),
        (Key::Enter, Mods::default()),
    ] {
        rt.key(KeyEvent { key, mods });
    }
    step(rt);
    // Copy and paste as the platform binds them (Cmd+C/V, Ctrl+Shift+C/V).
    rt.update(|d, tx| {
        d.shortcut(crate::keys::Shortcut::Copy, tx);
        d.shortcut(crate::keys::Shortcut::Paste, tx);
    });
    step(rt);
}

/// The document input requests sent since the last look.
fn sent_document_input(client: &Client) -> Vec<(u32, phux_protocol::wire::frame::DocumentInput)> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::SendDocumentInput { intent, .. },
            } => Some((request_id, intent)),
            _ => None,
        })
        .collect()
}

/// The producer refuses everything but the copy; the pane goes view only
/// and sends nothing more.
fn refuse_until_view_only(
    client: &Client,
    rt: &mut Runtime<Desk>,
    sent: Vec<(u32, phux_protocol::wire::frame::DocumentInput)>,
    copy: u32,
) {
    use phux_protocol::wire::frame::ErrorCode;
    for (request_id, _) in sent.into_iter().filter(|(id, _)| *id != copy) {
        crate::wire_fixture::refuse(
            client,
            request_id,
            ErrorCode::NotProducer,
            "the surface's producer is not connected",
        );
    }
    step(rt);
    let notice = rt.state.notice.as_ref().expect("the refusal is said");
    assert!(notice.text.contains("producer is not connected"));
    assert_eq!(rt.state.document_input_frame(&id(1)), None, "view only now");
    rt.key(crate::keys::plain(Key::Text("x".into())));
    step(rt);
    let sent = outbound(client);
    assert!(
        !sent.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::SendDocumentInput { .. },
                ..
            }
        )),
        "a view-only pane sends nothing"
    );
}

#[test]
fn a_controlled_surface_takes_a_click_and_keys_until_refused() {
    use phux_protocol::wire::frame::{DocumentInput, DocumentKey, ErrorCode};
    let (client, mut rt) = controlled_fixture();
    outbound(&client);
    assert_touch_ownership(&client, &mut rt);
    let board = rune::clipboard::memory();
    board.set_text("from this machine");
    rt.use_clipboard(&board);
    press_type_copy_and_paste(&mut rt);
    let sent = sent_document_input(&client);
    let intents: Vec<_> = sent.iter().map(|(_, intent)| intent.clone()).collect();
    assert_eq!(
        intents,
        [
            DocumentInput::Click { x: 3, y: 1 },
            DocumentInput::Click { x: 3, y: 1 },
            DocumentInput::Drag {
                from: (0, 0),
                to: (3, 1),
            },
            DocumentInput::Type { text: "h".into() },
            DocumentInput::Key {
                key: DocumentKey::Enter
            },
            DocumentInput::CopyClipboard { reply: 0 },
            DocumentInput::Paste {
                text: "from this machine".into(),
                chord: true,
            },
        ],
        "the letterbox press sends nothing; copy and paste trade clipboards"
    );
    // The host's clipboard lands on this machine's.
    let (copy, _) = sent[5].clone();
    let (paste, _) = sent[6].clone();
    crate::wire_fixture::answer(
        &client,
        copy,
        CommandValue::Bytes(b"from the host".to_vec()),
    );
    step(&mut rt);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("from the host")
    );
    // A paste the host could not press says why.
    crate::wire_fixture::refuse(
        &client,
        paste,
        ErrorCode::Unavailable,
        "nothing here can press the paste chord",
    );
    step(&mut rt);
    let notice = rt.state.notice.as_ref().expect("the paste failure is said");
    assert!(
        notice.text.contains("Could not paste on the host"),
        "{}",
        notice.text
    );
    refuse_until_view_only(&client, &mut rt, sent, copy);
}

#[test]
fn a_delayed_document_paste_respects_new_surface_and_runtime_owners() {
    use phux_protocol::wire::frame::DocumentInput;
    for replace in [false, true] {
        let (old, mut rt) = controlled_fixture();
        let (new, mut next) = controlled_fixture();
        let board = rune::clipboard::memory();
        board.set_text("private clipboard text");
        rt.use_clipboard(&board);
        outbound(&old);
        outbound(&new);
        rt.update(|desk, tx| {
            assert!(desk.paste_into_document(tx));
            if replace {
                desk.replace_connection(crate::desk::link::Replacement::Retry);
                // The next real client has the same numeric resource handle
                // and a fully decoded, admitted surface. It is not our owner.
                std::mem::swap(&mut desk.connection, &mut next.state.connection);
            } else {
                desk.toggle_settings();
            }
        });
        rt.frame(0.0);
        for client in [&old, &new] {
            assert!(
                outbound(client).iter().all(|frame| !matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::SendDocumentInput {
                            intent: DocumentInput::Paste { .. },
                            ..
                        },
                        ..
                    }
                )),
                "a queued paste cannot address a hidden or replacement surface"
            );
        }
    }
}

fn assert_touch_ownership(client: &Client, rt: &mut Runtime<Desk>) {
    use phux_protocol::wire::frame::DocumentInput;
    use rune::TouchPhase::{Cancelled, Ended, Moved, Started};

    let [x, y] = rt.state.connection.origins[&id(1)];
    let [w, h] = rt.state.connection.areas[&id(1)];
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    for (lift, dx) in [
        (Cancelled, 0.0),
        (Cancelled, 40.0),
        (Ended, 0.0),
        (Ended, 40.0),
    ] {
        rt.touch(1, Started, x, y, 10.0);
        rt.frame(0.65);
        assert!(
            document_intents(client).is_empty(),
            "a hold is not a remote click"
        );
        rt.touch(1, Moved, x + dx, y, 10.7);
        rt.frame(0.0);
        rt.touch(1, lift, x + dx, y, 10.8);
        rt.frame(0.0);
        let sent = document_intents(client);
        if lift == Cancelled {
            assert!(
                sent.is_empty(),
                "a cancelled hold must never act on the host"
            );
        } else if dx == 0.0 {
            assert!(matches!(sent.as_slice(), [DocumentInput::Click { .. }]));
        } else {
            assert!(matches!(sent.as_slice(), [DocumentInput::Drag { .. }]));
        }
        assert!(!rt.touching());
    }
}

fn document_intents(client: &Client) -> Vec<phux_protocol::wire::frame::DocumentInput> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::SendDocumentInput { intent, .. },
                ..
            } => Some(intent),
            _ => None,
        })
        .collect()
}

/// On a phone a tap on a screen that takes input brings the keyboard, and
/// its keys type into the screen, not the terminal behind it.
#[test]
fn a_phone_types_into_a_controlled_surface() {
    use crate::desk::phone::{Phone, Soft};
    use phux_protocol::wire::frame::{DocumentInput, DocumentKey};
    let (client, mut rt) = controlled_fixture();
    let mut phone = Phone::default();
    phone.keyboard = false;
    rt.state.phone = Some(phone);
    outbound(&client);
    assert!(!rt.state.phone_keyboard_visible());
    rt.update(|d, tx| {
        d.document_press(&id(1), [250.0, 75.0, 400.0, 100.0]);
        d.soft(&Soft::Char('h'), tx);
        d.soft(&Soft::Key(Key::Backspace), tx);
        // The system keyboard commits text, and Return as a newline.
        assert!(d.document_text("hi"));
        assert!(d.document_text("\n"));
    });
    assert!(
        rt.state.phone_keyboard_visible(),
        "a tap brings the keyboard"
    );
    step(&mut rt);
    let typed = |t: &str| DocumentInput::Type { text: t.into() };
    let key = |key| DocumentInput::Key { key };
    let sent = document_intents(&client);
    assert!(
        matches!(sent.first(), Some(DocumentInput::Click { .. })),
        "{sent:?}"
    );
    assert_eq!(
        sent[1..],
        [
            typed("h"),
            key(DocumentKey::Backspace),
            typed("hi"),
            key(DocumentKey::Enter)
        ]
    );
}
