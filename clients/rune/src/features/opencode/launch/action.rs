//! The New action on Sessions and the sidebar, with its factual status.

use rune::El;
use rune_kit::ButtonVariant;

use super::{Status, compact_cwd, launchable, opted_out, target};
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

fn paired(desk: &Desk) -> bool {
    desk.phone
        .as_ref()
        .is_none_or(|phone| phone.query.text.trim().is_empty())
}

pub(crate) fn starter(desk: &Desk, t: &Tokens) -> Option<El> {
    (paired(desk) && !opted_out(desk) && launchable(desk)).then(|| control(desk, t))
}

fn control(desk: &Desk, t: &Tokens) -> El {
    // A phone sheet action is a body-size touch target; a desktop sidebar
    // keeps the compact row size.
    let size = if desk.phone.is_some() {
        Size::LARGE.touch(true)
    } else {
        Size::SMALL
    };
    let label = if paired(desk) {
        "OpenCode"
    } else if desk.phone.is_some() && t.large_text() {
        "New OpenCode"
    } else {
        "New OpenCode session"
    };
    let pending = desk.features.opencode.launch.pending.is_some();
    let new = Button::new("opencode-new-session", label, ButtonVariant::Outline, size)
        .disabled(pending)
        .build(t)
        .label("New OpenCode session")
        .radius(t.radius.full);
    // A held button keeps the single-flight guard visible and never runs.
    if pending {
        new
    } else {
        new.on_press(|desk: &mut Desk| super::start(desk))
    }
}

pub(crate) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    // An explicit opt-out or an older server has no launch control, and no
    // status from an earlier machine or connection leaks into this one.
    if opted_out(desk) || !wanted(desk) {
        return None;
    }
    let actions = rune::col().w_full().gap(t.space.s2);
    let actions = if desk.phone.is_some() {
        actions
    } else {
        actions.px(t.space.s2)
    };
    Some(
        actions
            .children((!paired(desk)).then(|| control(desk, t)))
            .child(status_el(desk, t)),
    )
}

/// The action's status line, always present: the resolved target while idle,
/// else what the launch is actually doing.
fn status_el(desk: &Desk, t: &Tokens) -> El {
    // The visible target keeps a short path whole and the leaf of a long
    // one; the full executing-host path stays in the accessibility
    // description, far from the local UI's `$HOME` alias.
    let (words, full) = desk.features.opencode.launch.status.map_or_else(
        || {
            target(desk).map_or_else(
                |status| (status.words().to_owned(), None),
                |target| {
                    let full = format!(
                        "{} · {} · {}",
                        desk.machines.label(),
                        target.name,
                        target.cwd
                    );
                    let shown = format!(
                        "{} · {} · {}",
                        desk.machines.label(),
                        target.name,
                        compact_cwd(&target.cwd)
                    );
                    (shown, Some(full))
                },
            )
        },
        |status| (status.words().to_owned(), None),
    );
    let phone = desk.phone.is_some();
    let font = if phone { t.phone.caption } else { t.ty.caption };
    let line = rune::text(words)
        .key("opencode-launch-status")
        .role("status")
        .w_full()
        .font(font)
        .color(t.roles.text.dim.paint());
    // A long unbroken leaf must still break on a phone; desktop keeps one line.
    let line = if phone {
        line.wrap_anywhere()
    } else {
        line.truncate()
    };
    if let Some(full) = full {
        line.description(full)
    } else {
        line
    }
}
