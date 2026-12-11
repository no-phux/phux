use super::*;
use session_view::composer::ComposerHost;

/// Same flow on both revisions: the receipt lane disappears while a draft
/// was in flight. The source's actual footer and draft are then painted.
#[test]
fn phone_endpoint_recheck_visual_review_frames() {
    if crate::test_support::snap::dir("opencode-phone").is_none() {
        return;
    }
    for (size, tag) in [(SMALL, "320x568"), (PHONE, "393x852")] {
        for dark in [false, true] {
            reconnect(size, tag, dark);
        }
    }
}

fn reconnect(size: (f32, f32), tag: &str, dark: bool) {
    let (_, mut rt) = phone_window_full(endpoint_server(), true, false, &[], size, dark, None);
    assert!(open_from_sessions(&mut rt));
    let (old, said) = plug(&mut rt);
    session_info(&mut rt, &said);
    transcript(&mut rt, &said);
    let field = rt.find("prompt").unwrap();
    tap(&mut rt, field);
    rt.paste("Keep the session open.\nCheck before sending again.");
    settle(&mut rt);
    rt.update(ComposerHost::composer_send);
    settle(&mut rt);
    assert!(matches!(old.try_recv(), Ok(Write::Send { .. })));
    assert!(rt.state.composer_edit().text.is_empty());
    let (new, _) = plug(&mut rt);
    assert!(new.try_recv().is_err(), "a replacement never resends");
    assert!(rt.state.phone_keyboard_visible());
    let theme = if dark { "dark" } else { "light" };
    snap_at(
        &mut rt,
        &format!("recheck-pending-prompt-{theme}-{tag}-2x"),
        size,
        "a pending prompt's native endpoint was replaced with the keyboard still up",
    );
    let draft = rt.state.composer_edit().text.clone();
    let done = rt
        .find("opencode-phone-done")
        .expect("Done above the keyboard");
    tap(&mut rt, done);
    assert!(!rt.state.phone_keyboard_visible());
    assert_eq!(rt.state.composer_edit().text, draft);
    assert!(new.try_recv().is_err(), "Done does not send");
}
