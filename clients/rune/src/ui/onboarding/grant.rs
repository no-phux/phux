//! The permissions sheet: where the pass stands, each permission and why,
//! the program to drag into System Settings, and the restart that puts a
//! grant into the panes. Over the Agents step, or over the panes from
//! Manage Permissions.

use std::path::Path;

use rune::DragItem;

use super::*;
use crate::desk::onboarding::Busy;
use crate::onboarding::Permissions;
use crate::ui::tokens::SheetWidth;
use crate::ui::{ListRow, Rhythm, Rule, Sheet};

/// The window docks System Settings beside this panel, so the panel
/// reports where it lies.
pub(in crate::ui) fn grant_sheet(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let ob = &desk.onboarding;
    let perms = ob.permissions.ready();
    let mut rows = col().w_full();
    for (at, service) in Service::ALL.into_iter().enumerate() {
        if at > 0 {
            rows = rows.child(Rule::Strong.line(t));
        }
        rows = rows.child(permission(desk, service, perms, t));
    }
    let body = col()
        .w_full()
        .gap(s.s4)
        .child(status(desk, t))
        .child(rows)
        .children(target(desk, t))
        .children(apply(desk, t));
    Sheet::new(
        "grant",
        "Manage permissions",
        SheetWidth::Compact,
        Desk::close_grant_sheet,
    )
    .dress(|panel| {
        panel
            .on_screen_layout(|d: &mut Desk, at| d.onboarding.dock.sheet_at = at)
            .on_layout(|d: &mut Desk, at| d.onboarding.dock.sheet_in_window = at)
    })
    .build(desk, body, t)
}

/// Where things stand in a few words, and the one press that grants
/// everything still missing.
fn status(desk: &Desk, t: &Tokens) -> El {
    let ob = &desk.onboarding;
    let waiting = ob.pass.and_then(|pass| pass.open);
    let (state, words) = match (&ob.permissions, ob.busy, waiting) {
        (_, Some(Busy::Moving), _) => {
            (State::Working, "Moving the server into phux Server…".into())
        }
        (_, Some(Busy::Restarting), _) => (State::Working, "Restarting the server…".into()),
        (Probe::Asking, ..) => (State::Working, "Checking…".into()),
        (Probe::Unsupported, ..) => (State::Unknown, UPDATE.to_owned()),
        (Probe::Failed(why), ..) => (State::Failed, why.clone()),
        (Probe::Ready(perms), _, Some(service)) => (
            State::Working,
            format!(
                "{} · turn on {} in System Settings",
                perms.progress(),
                service.title()
            ),
        ),
        (Probe::Ready(perms), ..) if perms.missing().is_some() => {
            (State::NeedsYou, perms.progress())
        }
        (Probe::Ready(perms), ..) if perms.needs_apply() => (
            State::NeedsYou,
            format!("{} · restart to apply", perms.progress()),
        ),
        (Probe::Ready(perms), ..) => (State::Done, perms.progress()),
    };
    let missing = ob
        .permissions
        .ready()
        .is_some_and(|p| p.missing().is_some());
    let passing = ob.pass.is_some_and(|pass| pass.only.is_none());
    let all = (missing && !passing && ob.busy.is_none()).then(|| {
        button(
            "grant-all",
            "Grant all",
            ButtonVariant::Submit,
            Size::LARGE,
            t,
        )
        .on_press(Desk::grant_all)
    });
    row()
        .key("grant-status")
        .w_full()
        .min_h(t.space.touch_min)
        .gap(t.space.s3)
        .items_center()
        .child(tone_badge(t, state, Some(words)))
        .child(el().grow(1.0))
        .children(all)
}

/// A word where a button would be: Granted, or that it waits on a restart.
fn word(words: &'static str, t: &Tokens) -> El {
    text(words)
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
}

/// One permission: what it is, why, and Grant or how it stands.
fn permission(desk: &Desk, service: Service, perms: Option<&Permissions>, t: &Tokens) -> El {
    let granted = perms.is_some_and(|p| p.grant(service) == words::Grant::Granted);
    let open = desk.onboarding.pass.and_then(|pass| pass.open) == Some(service);
    let decided = if perms.is_some_and(|p| p.stale(service)) {
        word("Restart to apply", t)
    } else if granted {
        good("Granted", t)
    } else {
        let label = if open { "Open again" } else { "Grant…" };
        quiet(format!("grant-{}", service.id()), label, t)
            .on_press(move |d: &mut Desk| d.grant(service))
    };
    ListRow::new(
        format!("permission-{}", service.id()),
        service.title(),
        Rhythm::Form,
    )
    .flush()
    .detail(service.why(), t)
    .description(service.why())
    .trailing(decided)
    .build(t)
}

/// What to say beside the program to drag. An app keeps its access; a bare
/// file (Homebrew, a source or development build) is granted as that exact
/// file, which the person should know before dragging it.
fn drag_note(path: &Path) -> String {
    if words::is_app(path) {
        let name = words::target_name(path);
        format!("If {name} isn't in the list, drag it in from here. The list updates on its own.")
    } else {
        "Access is for this exact file, so macOS asks again when it changes. The phux installer \
         adds a signed phux Server that keeps it."
            .to_owned()
    }
}

/// The program the server's access goes to, as a badge to drag into System
/// Settings' list, under its real name, while anything is still to grant.
fn target(desk: &Desk, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let ob = &desk.onboarding;
    // Nothing left to grant: nothing left to drag.
    if ob
        .permissions
        .ready()
        .is_some_and(|p| p.missing().is_none())
    {
        return None;
    }
    let path = ob.bundle.as_ref()?;
    let name = words::target_name(path);
    Some(
        row()
            .w_full()
            .gap(s.s3)
            .items_center()
            .child(
                col()
                    .key("grant-drag")
                    .gap(s.s1)
                    .padding(s.icon_gap)
                    .radius(t.radius.md)
                    .items_center()
                    .cursor(rune::Cursor::Grab)
                    .label(format!("{name}, drag into the list"))
                    .drag_out(|d: &Desk| {
                        d.onboarding
                            .bundle
                            .as_ref()
                            .map(|b| DragItem::new().file(b))
                    })
                    .child(art(desk.badge_image(), GEOMETRY.badge).radius(t.radius.md))
                    .child(
                        text(name)
                            .font(t.ty.caption)
                            .color(t.roles.text.text.paint()),
                    ),
            )
            .child(
                col()
                    .key("grant-drag-note")
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(s.s1)
                    .child(note(drag_note(path), Align::Start, t))
                    // Which file, since its name alone doesn't say.
                    .children((!words::is_app(path)).then(|| {
                        text(path.display().to_string())
                            .font(t.ty.caption)
                            .color(t.roles.text.dim.paint())
                            .truncate()
                    })),
            ),
    )
}

/// A grant made while the server ran isn't in its panes yet: one button
/// restarts it, during a pass too (which it ends), since a pass only
/// restarts by itself at its end and with nothing running.
fn apply(desk: &Desk, t: &Tokens) -> Option<El> {
    let ob = &desk.onboarding;
    let needed = ob.permissions.ready().is_some_and(Permissions::needs_apply);
    if !needed || ob.busy.is_some() {
        return None;
    }
    Some(
        col()
            .key("grant-apply")
            .w_full()
            .gap(t.space.s2)
            .child(Rule::Strong.line(t))
            .child(note(
                "Your panes get this access when the server restarts. Panes reopen and running \
                 programs are interrupted.",
                Align::Start,
                t,
            ))
            .child(row().w_full().child(el().grow(1.0)).child(
                quiet("grant-restart", "Restart server to apply", t).on_press(Desk::restart_server),
            )),
    )
}

#[cfg(test)]
pub(super) mod tests;
