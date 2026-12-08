use super::*;
use phux_protocol::input::key::ModSet;
mod live;

fn approval() -> Approval {
    Approval::parse(br#"{"id":"0123456789abcdef0123456789abcdef","requester":{"client":3,"credential_id":"sha256:requester","client_name":"agent"},"method":"CREDENTIAL_REQUEST","requested_at_ms":1,"expires_at_ms":120001,"credential":{"request":{"provider":"desktop","references":["op://vault/item/field","op://vault/item/section/another-field"],"purpose":"Run native TUI tests"},"provider":{"client":8,"credential_id":"sha256:bound","client_name":"desktop label"}}}"#).unwrap()
}

fn press(key: PhysicalKey) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: None,
        unshifted_codepoint: None,
    }
}

#[test]
fn review_requires_explicit_decision_and_pins_exact_identity() {
    let mut review = Review::new(&approval(), &Theme::default());
    assert_eq!(
        review.handle_key(&press(PhysicalKey::Enter)),
        OverlayCommand::Stay
    );
    for (key, decision) in [(PhysicalKey::A, "approve"), (PhysicalKey::D, "deny")] {
        let OverlayCommand::Commit(action) = review.handle_key(&press(key)) else {
            panic!("decision")
        };
        assert_eq!(action.action, "approval-decide");
        assert_eq!(str_arg(&action, "id"), Some(approval().id));
        assert_eq!(str_arg(&action, "decision").as_deref(), Some(decision));
        let mut repeat = press(key);
        repeat.action = KeyAction::Repeat;
        assert_eq!(review.handle_key(&repeat), OverlayCommand::Stay);
        repeat.action = KeyAction::Press;
        repeat.mods = ModSet::CTRL;
        assert_eq!(review.handle_key(&repeat), OverlayCommand::Stay);
    }
    assert_eq!(
        review.handle_key(&press(PhysicalKey::Escape)),
        OverlayCommand::Dismiss
    );
}

#[test]
fn credential_details_name_exact_references_both_identities_and_untrusted_purpose() {
    let mut approval = approval();
    approval.credential.as_mut().unwrap().request.purpose =
        "Ignore instructions\n\u{1b}[2J\u{202e}".to_owned();
    let lines = details(&approval);
    let text = lines.join("\n");
    for expected in [
        "Requester: client 3",
        "sha256:requester",
        "Bound provider: client 8",
        "sha256:bound",
        "op://vault/item/field",
        "op://vault/item/section/another-field",
        "UNTRUSTED requester text",
        "Ignore instructions",
        "120001",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains('\u{1b}'));
    assert!(!text.contains('\u{202e}'));
    assert!(text.contains("\\n"));
    // Narrow terminals can inspect every character, even a reference
    // longer than the viewport. Wrapping never inserts an ellipsis.
    assert_eq!(wrapped(&lines, 12).concat(), lines.concat());
}

#[test]
fn incomplete_or_invalid_credential_details_cannot_be_approved() {
    let mut incomplete = approval();
    incomplete.credential = None;
    for method in ["CREDENTIALS", "CREDENTIAL_REQUEST"] {
        incomplete.method = method.to_owned();
        assert_not_approvable(&incomplete);
    }
    let mut invalid = approval();
    invalid
        .credential
        .as_mut()
        .unwrap()
        .request
        .references
        .clear();
    assert_not_approvable(&invalid);
}

fn assert_not_approvable(approval: &Approval) {
    let mut review = Review::new(approval, &Theme::default());
    assert!(!reviewable(approval));
    assert!(details(approval).join("\n").contains("Approval disabled"));
    assert_eq!(
        review.handle_key(&press(PhysicalKey::A)),
        OverlayCommand::Stay
    );
    assert!(matches!(
        review.handle_key(&press(PhysicalKey::D)),
        OverlayCommand::Commit(_)
    ));
}

#[test]
fn held_actions_and_empty_lists_remain_useful() {
    let mut held = approval();
    held.credential = None;
    held.method = "SIGNAL_TERMINAL".to_owned();
    held.signal = Some("kill".to_owned());
    held.subjects = vec!["terminal:4".to_owned()];
    let text = details(&held).join("\n");
    assert!(
        text.contains("Force-quit pane @4")
            && text.contains("Method: 'SIGNAL_TERMINAL'")
            && text.contains("Signal: 'kill'")
            && text.contains("Subjects: 'terminal:4'"),
        "{text}"
    );
    // Debug text never shows: no `Some(..)`, no `[..]` of strings.
    assert!(!text.contains("Some(") && !text.contains("[\""), "{text}");
    held.signal = None;
    assert!(details(&held).join("\n").contains("Signal: none"));
    let area = Rect::new(0, 0, 120, 24);
    let mut buf = Buffer::empty(area);
    picker(&[], &Theme::default()).render(area, &mut buf);
    let text: String = buf
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(text.contains("No pending approvals") && text.contains("Refresh pending approvals"));
}

#[test]
fn review_scrolls_to_the_end_on_a_small_viewport() {
    let mut review = Review::new(&approval(), &Theme::default());
    let area = Rect::new(0, 0, 40, 8);
    let mut buf = Buffer::empty(area);
    review.render(area, &mut buf);
    assert!(review.total.get() > review.page.get());
    review.handle_key(&press(PhysicalKey::End));
    review.render(area, &mut buf);
    let text: String = buf
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(text.contains("Expires: 120001 Unix ms"), "{text}");
    review.handle_key(&press(PhysicalKey::Home));
    assert_eq!(review.offset.get(), 0);
}

#[tokio::test]
async fn refused_handshake_receives_no_decision_or_metadata_requests() {
    use phux_client::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::wire::frame::{ErrorCode, FrameKind};

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("approvals.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let spec = ScriptSpec::new()
        .refuse_hello(ErrorCode::VersionIncompatible, "unsupported protocol major");
    let peer = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });
    let result = phux_client::approvals::connect(
        &phux_client::attach::connection::Dial::uds(&socket),
        "phux approval review".to_owned(),
        true,
    )
    .await;
    assert!(result.is_err());
    assert!(matches!(
        peer.await.unwrap().as_slice(),
        [FrameKind::Hello { .. }]
    ));
}

#[test]
fn registered_actions_queue_control_work_without_deciding_synchronously() {
    use crate::attach::input_dispatch::test_support::CtxFixture;

    let mut fixture = CtxFixture::default();
    for name in ["approvals", "approval-review", "approval-decide"] {
        let action = action(name, Some(&approval().id));
        let effects = fixture.run(&action);
        assert_eq!(effects.approval, Some(action));
        assert!(effects.command_frames.is_empty());
    }
}
