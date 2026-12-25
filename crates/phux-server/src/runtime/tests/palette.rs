//! Whose default colours a shared pane has (`VIEWPORT_COLORS`).

use super::*;
use crate::runtime::commands::terminal::handle_viewport_colors;
use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};

const fn colors(background: u8) -> TerminalDefaultColors {
    const fn gray(v: u8) -> TerminalColor {
        TerminalColor { r: v, g: v, b: v }
    }
    TerminalDefaultColors {
        foreground: gray(255 - background),
        background: gray(background),
    }
}

/// The backgrounds the pane was given since the last look.
fn given(receiver: &mut StubRx) -> Vec<u8> {
    std::iter::from_fn(|| receiver.default_colors.try_recv().ok())
        .map(|request| request.colors.background.r)
        .collect()
}

/// A light desktop and a dark phone share a pane: it has the colours of the
/// one used last, and does not flip when the other only changes its theme.
#[test]
fn a_shared_pane_has_the_colours_of_the_view_last_used() {
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let mut receiver = register_stub(&state, pane);
    let desk = attach_client(&state, "home");
    handle_viewport_resize(&state, desk, &ViewportInfo::new(160, 48));
    handle_viewport_colors(&state, desk, colors(250));
    let phone = attach_client(&state, "home");
    handle_viewport_resize(&state, phone, &ViewportInfo::new(44, 30));
    handle_viewport_colors(&state, phone, colors(10));
    assert_eq!(given(&mut receiver), [250, 10], "each as it comes");

    let uses = |who| state.with_mut(|s| note_client_activity(s, who));
    uses(phone);
    assert!(given(&mut receiver).is_empty(), "it has them already");
    uses(desk);
    uses(desk);
    assert_eq!(given(&mut receiver), [250], "typing on the desktop, once");
    handle_viewport_colors(&state, phone, colors(20));
    assert!(
        given(&mut receiver).is_empty(),
        "the phone is only looked at"
    );
    handle_viewport_colors(&state, desk, colors(240));
    assert_eq!(given(&mut receiver), [240], "the desktop's new theme");
    uses(phone);
    assert_eq!(given(&mut receiver), [20], "the phone's newest colours");

    state.with_mut(|s| s.detach(phone));
    uses(desk);
    assert_eq!(given(&mut receiver), [240], "after the phone has left");
}
