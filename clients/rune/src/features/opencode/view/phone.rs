//! Phone-preview chrome around session-view's own scrollable timeline.

use opencode_kit::model::{capitalize, effort_label, is_default_effort};
use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use session_view::palette::Pal;
use session_view::pickers::{Kind, PickerHost as _, view};

use super::{Seen, connection, open_terminal, timeline_dock, write_dock};
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens, phone::page_margin};

mod approval;

pub(super) fn timeline(
    desk: &Desk,
    id: &ResourceId,
    seen: Seen<'_>,
    writes: bool,
    body: El,
    p: &Pal,
    t: &Tokens,
) -> El {
    let controls = writes
        && session_view::dock::shown(desk).is_none()
        && super::compose::acp_showing(desk, id).is_none();
    let header = row()
        .key("opencode-phone-header")
        .w_full()
        .min_h(session_view::style::HEADER_H)
        .items_center()
        .px(if controls { t.space.s2 } else { page_margin() })
        .gap(t.space.s1)
        .child(status(connection(seen, writes), t).grow(if controls { 0.0 } else { 1.0 }))
        .children(controls.then(|| choices(desk, p, t)))
        .children(open_terminal(desk, id, t));
    let dock = timeline_dock(desk, id, writes, t, || {
        let phone = desk.phone.as_ref()?;
        let dock =
            approval::panel(desk, t, phone.stage[1]).unwrap_or_else(|| write_dock(desk, id, p, t));
        Some(dock.live_offset(phone.ride.lag()))
    });
    col()
        .key(format!("opencode-{id}"))
        .role("region")
        .label("OpenCode timeline")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.roles.layer.ground.paint())
        .children(refusal(desk, seen, t))
        .child(header)
        .child(body)
        .children(dock)
        .children(
            desk.phone
                .as_ref()
                .filter(|_| controls)
                .into_iter()
                .flat_map(|phone| session_view::pickers::drawer::layer(desk, p, phone.stage[1])),
        )
}

fn choices(desk: &Desk, p: &Pal, t: &Tokens) -> El {
    let selected = desk.selection();
    let choice = |kind, name: &str, label: &str| {
        view::trigger(desk, p, kind, label, p.muted, false)
            .label(format!("{name}: {label}"))
            .px(t.space.s1)
            .center()
            .min_w(t.space.touch_min)
            .h(t.space.touch_min)
            .shrink()
    };
    let model = desk.pickers().model_name(&selected.model);
    let model = if model.is_empty() { "Model" } else { &model };
    row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .children(
            desk.picker_show_agent()
                .then(|| choice(Kind::Agent, "Agent", &capitalize(&selected.agent))),
        )
        .child(choice(Kind::Model, "Model", model).grow(1.0))
        .children(desk.has_effort().then(|| {
            let effort = &selected.model.variant;
            let label = if is_default_effort(effort) {
                "Default".to_owned()
            } else {
                effort_label(effort)
            };
            choice(Kind::Effort, "Effort", &label)
        }))
}

fn status(words: &str, t: &Tokens) -> El {
    text(words)
        .font(t.phone.caption)
        .color(t.roles.text.dim.paint())
        .wrap()
}

fn refusal(desk: &Desk, seen: Seen<'_>, t: &Tokens) -> Option<El> {
    let Seen::Stopped(why) = seen else {
        return None;
    };
    Some(
        col()
            .w_full()
            .px(page_margin())
            .pt(t.space.s2)
            .child(status(&why.sentence(desk.machines.label()), t)),
    )
}
