//! Phone-preview chrome around session-view's own scrollable timeline.

use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use session_view::{TimelineHost, palette::Pal};

use super::{Seen, Stream, open_terminal, reconnecting_dock, timeline_stamp, write_dock};
use crate::desk::Desk;
use crate::features::opencode::compose;
use crate::ui::Size;
use crate::ui::tokens::{Paint, Tokens, Voice, phone::page_margin};

mod approval;

pub(super) fn timeline(
    desk: &Desk,
    id: &ResourceId,
    native: &str,
    seen: Seen<'_>,
    p: &Pal,
    t: &Tokens,
) -> El {
    let title = desk
        .session_title(native)
        .filter(|title| !title.trim().is_empty())
        .filter(|title| {
            desk.addressable_of(id)
                .is_none_or(|row| row.label != *title)
        });
    let writes = compose::writable(desk, id);
    let held = desk.transcript(native).is_some();
    let status_words = connection(seen, writes, held);
    let has_terminal = open_terminal(desk, id, Size::SMALL, t).is_some();
    let stamp = (
        timeline_stamp(desk, native, writes, p, t),
        title.clone(),
        status_words.clone(),
        has_terminal,
    );
    let area = rune::region_with(format!("opencode-phone-body-{native}"), stamp, || {
        let header = row()
            .key("opencode-phone-header")
            .w_full()
            .min_h(session_view::style::HEADER_H)
            .items_center()
            .px(page_margin())
            .gap(t.space.s2)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .children(title.map(|title| {
                        text(title)
                            .font(t.phone.caption.semibold())
                            .color(t.roles.text.text.paint())
                            .min_w(0.0)
                            .truncate()
                    }))
                    .child(status(&status_words, t)),
            )
            .children(open_terminal(desk, id, Size::SMALL, t));
        session_view::diagram::prepare(desk);
        rune::el()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(session_view::timeline_area(
                desk,
                p,
                native,
                desk.transcript(native),
                Vec::new(),
                Some(header),
            ))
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
        // Stationary top-pinned header overlay keeps scroll-{id} sticky-free for PoseOnly.
        .child(area)
        .children(if writes {
            phone_dock(desk, id, p, t)
        } else if desk.shown_resource() == Some(id) && desk.features.opencode.live.rechecking(id) {
            Some(reconnecting_dock(t))
        } else {
            None
        })
}

fn connection(seen: Seen<'_>, writes: bool, held: bool) -> String {
    let state = match seen {
        Seen::Looking if held => "Reconnecting…",
        Seen::Looking | Seen::Open(Stream::Connecting) => "Connecting…",
        Seen::Open(Stream::Live) => "Live",
        Seen::Open(Stream::Down) => "Reconnecting…",
        Seen::Stopped(_) => "Not connected",
    };
    if writes || matches!(seen, Seen::Looking) {
        state.to_owned()
    } else {
        format!("Read-only · {state}")
    }
}

fn phone_dock(desk: &Desk, id: &ResourceId, p: &Pal, t: &Tokens) -> Option<El> {
    let phone = desk.phone.as_ref()?;
    let dock =
        approval::panel(desk, t, phone.stage[1]).unwrap_or_else(|| write_dock(desk, id, p, t));
    Some(dock.live_offset(phone.ride.lag()))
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
