//! A touch-sized face for the upstream permission dock. Request selection,
//! delivery, and priority against questions stay with session-view and Desk.

use opencode_kit::model::Pending;
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::ButtonVariant;
use session_view::TimelineHost;
use session_view::dock::{DockHost, permission};

use crate::desk::Desk;
use crate::features::opencode::compose::guard_approval;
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
    let who = permission::origin(desk, &session);
    let what = permission::description(&action).unwrap_or(&action);
    // Keep the action buttons in view even if a tool sends long arguments
    // or a long list of matched paths. The entire request remains readable.
    let details = col()
        .key(format!("permission-details-{id}"))
        .w_full()
        .gap(t.space.s1)
        .max_h((height * 0.33).max(t.space.touch_min))
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .children(
            who.as_deref()
                .into_iter()
                .chain([what, message.as_str()])
                .chain(input.iter().chain(&resources).map(String::as_str))
                .filter(|line| !line.trim().is_empty())
                .map(|line| {
                    text(line.to_owned())
                        .font(t.phone.caption)
                        .color(t.roles.text.dim.paint())
                        .wrap_anywhere()
                }),
        );
    Some(
        col()
            .key("dock")
            .w_full()
            .px(page_margin())
            .pb(t.space.s3)
            .child(
                col()
                    .key(permission::PERMISSION_FOCUS)
                    .w_full()
                    .role("region")
                    .labelled_by("permission-title")
                    .focusable(true)
                    .tab_index(-1)
                    .on_key_preview(guard_approval)
                    .radius(t.radius.lg)
                    .fill(t.roles.layer.raised.paint())
                    .padding(t.space.s3)
                    .gap(t.space.s3)
                    .child(
                        text(title)
                            .key("permission-title")
                            .font(t.phone.caption.semibold())
                            .color(t.roles.text.text.paint())
                            .wrap(),
                    )
                    .child(details)
                    .child(actions(desk, &id, can_save, t)),
            ),
    )
}

fn actions(desk: &Desk, id: &str, can_save: bool, t: &Tokens) -> El {
    let enabled = !desk.dock_busy(id);
    let answer = |key, label, variant, decision| {
        let button = Button::new(key, label, variant, Size::SMALL.touch(true))
            .disabled(!enabled)
            .build(t);
        if !enabled {
            return button;
        }
        let id = id.to_owned();
        button.on_press_tx(move |desk: &mut Desk, tx: &mut Tx| {
            if !desk.dock_busy(&id) && permission::asked(desk).is_some_and(|ask| ask.id() == id) {
                permission::decide(desk, &id, decision, tx);
            }
        })
    };
    let once = answer("perm-once", "Allow once", ButtonVariant::Submit, "once");
    let deny = answer("perm-deny", "Deny", ButtonVariant::Outline, "reject");
    col()
        .w_full()
        .gap(t.space.s2)
        .child(row().flex_wrap().justify_end().gap(t.space.s2).child(deny).child(once))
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
