//! A touch-sized face for the upstream permission dock. Request selection,
//! delivery, and priority against questions stay with session-view and Desk.

use opencode_kit::model::{Pending, PermissionAutomation, PermissionInput};
use phux_design::Tone;
use rune::{Direction, El, ScrollSpec, col, icon, row, text};
use rune_kit::ButtonVariant;
use session_view::TimelineHost;
use session_view::dock::{DockHost, permission};

use crate::desk::Desk;
use crate::features::opencode::compose::guard_approval;
use crate::ui::icons;
use crate::ui::tokens::{Paint, Tokens, Voice, phone::page_margin};
use crate::ui::{Button, Size};

pub(super) fn panel(desk: &Desk, t: &Tokens, height: f32) -> Option<El> {
    let Pending::Permission {
        id,
        session,
        action,
        message,
        input,
        resources,
        can_save,
        automation,
        ..
    } = permission::asked(desk)?
    else {
        return None;
    };
    let waiting = desk.active_session_id().map_or(0, |session| {
        desk.dock_pending(session)
            .iter()
            .filter(|p| matches!(p, Pending::Permission { .. }))
            .count()
    });
    let title = if waiting > 1 {
        format!("Permission required · {waiting} waiting")
    } else {
        "Permission required".to_owned()
    };
    let tone = t.status.tone(Tone::NeedsYou);
    let head = request_head(permission::origin(desk, &session), &action, &message, t);
    let schedule = automation
        .as_deref()
        .and_then(|job| job.trigger.as_ref())
        .map(|trigger| desk.dock_automation_schedule(trigger));
    let code = code_block(
        input.as_deref(),
        automation.as_deref(),
        schedule.as_deref(),
        &resources,
        t,
    );
    let is_automation = automation.is_some();
    // Keep the action buttons in view even if a tool sends long arguments
    // or a long list of matched paths. The entire request remains readable.
    let details = col()
        .key(format!("permission-details-{id}"))
        .w_full()
        .max_h((height * 0.33).max(t.space.touch_min))
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().gap(t.space.s2).child(head).children(code));
    Some(
        col()
            .key("dock")
            .w_full()
            .px(page_margin())
            .pb(t.space.s3)
            .child(
                crate::ui::card(crate::ui::CardSize::Compact, t)
                    .key(permission::PERMISSION_FOCUS)
                    .w_full()
                    .role("region")
                    .labelled_by("permission-title")
                    .focusable(true)
                    .tab_index(-1)
                    .on_key_preview(guard_approval)
                    .border(t.space.hairline, tone.edge)
                    .gap(t.space.s3)
                    .child(
                        row()
                            .key("permission-heading")
                            .w_full()
                            .items_center()
                            .gap(t.space.s2)
                            .child(
                                icon(&icons::STATUS_NEEDS_YOU, t.icon.size.sm)
                                    .color(tone.ink)
                                    .a11y_hidden(),
                            )
                            .child(
                                text(title)
                                    .key("permission-title")
                                    .font(t.phone.body.semibold())
                                    .color(t.roles.text.text.paint())
                                    .wrap()
                                    .grow(1.0)
                                    .min_w(0.0),
                            ),
                    )
                    .child(details)
                    .child(actions(desk, &id, can_save, is_automation, t)),
            ),
    )
}

/// Who asks, what the tool does and the request's message, in reading order.
fn request_head(who: Option<String>, action: &str, message: &str, t: &Tokens) -> El {
    let head = col().w_full().gap(t.space.s1);
    let head = match who.filter(|who| !who.trim().is_empty()) {
        Some(who) => head.child(
            text(who)
                .font(t.phone.caption.medium())
                .color(t.roles.text.dim.paint())
                .wrap(),
        ),
        None => head,
    };
    let head = match permission::description(action) {
        Some(what) => head.child(
            text(what.to_owned())
                .font(t.phone.caption)
                .color(t.roles.text.text.paint())
                .wrap(),
        ),
        None if !action.trim().is_empty() => head.child(
            text(action.to_owned())
                .font(t.phone.mono_caption)
                .color(t.roles.text.text.paint())
                .wrap_anywhere()
                .dir(Direction::Ltr),
        ),
        None => head,
    };
    if message.trim().is_empty() {
        head
    } else {
        head.child(
            text(message.to_owned())
                .font(t.phone.caption)
                .color(t.roles.text.dim.paint())
                .wrap(),
        )
    }
}

/// One labelled field of the request, when it has words to show.
fn labelled(key: &str, value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| format!("{key}: {value}"))
}

/// The tool input's arguments or publish fields, one labelled line each.
fn input_lines(input: Option<&PermissionInput>) -> Vec<String> {
    match input {
        Some(PermissionInput::Arguments(args)) => args
            .iter()
            .filter(|(key, value)| !key.trim().is_empty() || !value.trim().is_empty())
            .map(|(key, value)| format!("{key}: {value}"))
            .collect(),
        Some(PermissionInput::Publish {
            title,
            provider,
            destination,
            visibility,
        }) => [
            ("title", title.as_str()),
            ("provider", provider.as_str()),
            ("destination", destination.as_str()),
            ("visibility", visibility.as_str()),
        ]
        .into_iter()
        .filter_map(|(key, value)| labelled(key, value))
        .collect(),
        None => Vec::new(),
    }
}

/// The automation's name, schedule and source, keeping every field visible
/// so an unattended approval shows what it will run and when.
fn automation_lines(
    automation: Option<&PermissionAutomation>,
    schedule: Option<&str>,
) -> Vec<String> {
    let Some(job) = automation else {
        return Vec::new();
    };
    [
        ("name", job.name.as_str()),
        ("schedule", schedule.unwrap_or("")),
        ("command", job.command.as_str()),
        ("code", job.code.as_str()),
        ("prompt", job.prompt.as_str()),
    ]
    .into_iter()
    .filter_map(|(key, value)| labelled(key, value))
    .collect()
}

/// Tool arguments, automation source and matched paths on one quiet code
/// surface, so what the request will be allowed to touch reads apart from
/// its prose. Machine text stays left-to-right (as upstream does) even in
/// a right-to-left window.
fn code_block(
    input: Option<&PermissionInput>,
    automation: Option<&PermissionAutomation>,
    schedule: Option<&str>,
    resources: &[String],
    t: &Tokens,
) -> Option<El> {
    let lines: Vec<El> = input_lines(input)
        .into_iter()
        .chain(automation_lines(automation, schedule))
        .chain(
            resources
                .iter()
                .filter(|line| !line.trim().is_empty())
                .cloned(),
        )
        .map(|line| {
            text(line)
                .font(t.phone.mono_caption)
                .color(t.roles.text.text.paint())
                .wrap_anywhere()
                .dir(Direction::Ltr)
        })
        .collect();
    (!lines.is_empty()).then(|| {
        col()
            .w_full()
            .gap(t.space.s1)
            .px(t.space.s2)
            .py(t.space.s2)
            .radius(t.radius.sm)
            .fill(t.roles.layer.sidebar.paint())
            .border(t.space.hairline, t.roles.border.muted.paint())
            .children(lines)
    })
}

fn actions(desk: &Desk, id: &str, can_save: bool, is_automation: bool, t: &Tokens) -> El {
    let enabled = !desk.dock_busy(id);
    let answer = |key, label, variant, decision| {
        let button = Button::new(key, label, variant, Size::SMALL.touch(true))
            .disabled(!enabled)
            .build(t);
        if !enabled {
            return button;
        }
        crate::features::opencode::compose::permission_action(desk, button, id, decision)
    };
    let once_label = if is_automation && !can_save {
        "Allow automation"
    } else {
        "Allow once"
    };
    let once = answer("perm-once", once_label, ButtonVariant::Submit, "once");
    let deny = answer("perm-deny", "Deny", ButtonVariant::Outline, "reject");
    col()
        .key(crate::features::opencode::compose::permission_key(desk, id))
        .w_full()
        .gap(t.space.s2)
        .child(
            row()
                .flex_wrap()
                .justify_end()
                .gap(t.space.s2)
                .child(deny)
                .child(once),
        )
        // The persistent decision is separate from the two one-time actions.
        .children(can_save.then(|| {
            row().justify_end().child(answer(
                "perm-always",
                "Allow always",
                ButtonVariant::Ghost,
                "always",
            ))
        }))
}
