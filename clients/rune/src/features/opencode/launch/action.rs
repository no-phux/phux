//! The New action on Sessions and the sidebar, with its factual status.

use phux_config_core::labs::{OPENCODE_TIMELINE, lab};
use rune::El;
use rune_kit::ButtonVariant;

use super::{Status, launchable, target};
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, Size};

/// Whether a phone Sessions query is about starting OpenCode, so the action
/// does not sit above an unrelated search.
fn asked(query: &str) -> bool {
    let query = query.to_ascii_lowercase();
    "opencode".starts_with(&query) || "new opencode session".starts_with(&query)
}

/// Whether this window and search should show the action at all: an unset or
/// on lab, a launch-capable server, and either no phone query or one that
/// asks about OpenCode, a pending launch, or a post-attempt status.
fn wanted(desk: &Desk) -> bool {
    if !launchable(desk) {
        return false;
    }
    let Some(phone) = desk.phone.as_ref() else {
        return true;
    };
    let query = phone.query.text.trim();
    if query.is_empty() {
        return true;
    }
    let launch = &desk.features.opencode.launch;
    asked(query)
        || launch.pending.is_some()
        || launch
            .status
            .is_some_and(|status| !matches!(status, Status::NoSession | Status::NoCwd))
}

fn control(desk: &Desk, t: &Tokens) -> El {
    let size = Size::SMALL.touch(desk.phone.is_some());
    let label = if desk.phone.is_some() && t.large_text() {
        "New OpenCode"
    } else {
        "New OpenCode session"
    };
    let pending = desk.features.opencode.launch.pending.is_some();
    let new = Button::new("opencode-new-session", label, ButtonVariant::Outline, size)
        .disabled(pending)
        .build(t);
    // A held button keeps the single-flight guard visible and never runs.
    if pending {
        new
    } else {
        new.on_press(|desk: &mut Desk| super::start(desk))
    }
}

pub(crate) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    let lab = lab(OPENCODE_TIMELINE)?;
    // An explicit opt-out or an older server has no launch control, and no
    // status from an earlier machine or connection leaks into this one.
    if desk.lab_choice(lab) == Some(false) || !wanted(desk) {
        return None;
    }
    let actions = rune::col().w_full().gap(t.space.s2);
    let actions = if desk.phone.is_some() {
        actions
    } else {
        actions.px(t.space.s2)
    };
    Some(actions.child(control(desk, t)).child(status_el(desk, t)))
}

/// The action's status line, always present: the resolved target while idle,
/// else what the launch is actually doing.
fn status_el(desk: &Desk, t: &Tokens) -> El {
    let words = desk.features.opencode.launch.status.map_or_else(
        || {
            target(desk).map_or_else(
                |status| status.words().to_owned(),
                |target| {
                    format!(
                        "{} · {} · {}",
                        desk.machines.label(),
                        target.name,
                        target.cwd
                    )
                },
            )
        },
        |status| status.words().to_owned(),
    );
    let font = if desk.phone.is_some() {
        t.phone.body
    } else {
        t.ty.caption
    };
    rune::text(words)
        .key("opencode-launch-status")
        .role("status")
        .w_full()
        .font(font)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere()
}
