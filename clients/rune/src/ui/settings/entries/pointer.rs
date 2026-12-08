//! The wheel, the trackpad and the page keys over the panes.
use super::{Category, Desk, Row, Spec, always, desktop_only};

pub(super) const WHEEL_ARROWS: Spec = Spec {
    category: Category::Terminal,
    title: "Scroll full-screen programs with arrows",
    detail: |_| {
        "Scrolling over a full-screen program that doesn't use the mouse sends Up and Down, \
         unless the program turned that off. Off, scrolling there does nothing, so it can't \
         recall old prompts in an agent's input."
    },
    aliases: "mouse wheel trackpad alternate scroll arrow keys history tui",
    shown: always,
    managed: |d| d.file.wheel_arrows.is_some(),
    row: Row::Switch {
        key: "set-wheel-arrows",
        on: |d| d.settings.wheel_arrows,
        press: Desk::toggle_wheel_arrows,
    },
};

pub(super) const SMOOTH_SCROLL: Spec = Spec {
    category: Category::Terminal,
    title: "Smooth scrolling",
    detail: |_| {
        "A mouse wheel's notches and Page Up and Down glide through history instead of \
         jumping whole rows. Reduce Motion always lands them at once."
    },
    aliases: "mouse wheel notch page up down history ease animate scrollback",
    shown: always,
    managed: |d| d.file.smooth_scroll.is_some(),
    row: Row::Switch {
        key: "set-smooth-scroll",
        on: |d| d.settings.smooth_scroll,
        press: Desk::toggle_smooth_scroll,
    },
};

pub(super) const TRACKPAD_GESTURES: Spec = Spec {
    category: Category::Terminal,
    title: "Trackpad gestures",
    detail: |_| {
        "Spread two fingers over a pane to zoom it and pinch to restore it, or double-tap \
         with two fingers. Swipe sideways from the sidebar's edge to show or hide it."
    },
    aliases: "pinch zoom magnify swipe sidebar touchpad multitouch",
    shown: desktop_only,
    managed: |d| d.file.trackpad_gestures.is_some(),
    row: Row::Switch {
        key: "set-trackpad-gestures",
        on: |d| d.settings.trackpad_gestures,
        press: Desk::toggle_trackpad_gestures,
    },
};
