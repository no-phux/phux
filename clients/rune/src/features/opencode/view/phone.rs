//! Phone-preview chrome around session-view's own scrollable timeline.

use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use session_view::palette::Pal;

use super::{
    Seen, connection, open_terminal, status_dot, status_tone, stopped_banner, timeline_dock,
    write_dock,
};
use crate::desk::Desk;
use crate::ui::Rule;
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
    let stacked = controls && t.large_text();
    let status =
        status(connection(seen, writes), status_tone(seen, None), t).key("opencode-phone-status");
    let choices =
        || super::compact_choices(desk, p, t.space.touch_min).key("opencode-phone-choices");
    let header = col()
        .key("opencode-phone-header")
        .w_full()
        .child(
            row()
                .w_full()
                .min_h(session_view::style::HEADER_H)
                .items_center()
                .px(if controls { t.space.s2 } else { page_margin() })
                .gap(t.space.s1)
                // grow(0) also resets the flex basis to zero. Preserve the
                // status's intrinsic width when it shares the picker row.
                .child(if controls && !stacked {
                    status
                } else {
                    status.grow(1.0)
                })
                .children((controls && !stacked).then(choices))
                .children(open_terminal(desk, id, t)),
        )
        .children(stacked.then(|| row().w_full().px(t.space.s2).child(choices())))
        .child(Rule::Muted.line(t));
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
                .flat_map(|phone| opencode_pickers::drawer::layer(desk, p, phone.stage[1])),
        )
}

fn status(words: &str, tone: phux_design::Tone, t: &Tokens) -> El {
    row()
        .items_center()
        .gap(t.space.s1)
        .min_w(0.0)
        .child(status_dot(tone, t))
        .child(
            text(words)
                .font(t.phone.caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .min_w(0.0),
        )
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
            .child(stopped_banner(
                &why.sentence(desk.machines.label()),
                t.phone.caption,
                t,
            )),
    )
}
