//! Phone-preview chrome around session-view's own scrollable timeline.

use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use session_view::{TimelineHost, palette::Pal};

use super::{Seen, Stream, open_terminal};
use crate::desk::Desk;
use crate::ui::Size;
use crate::ui::tokens::{Paint, Tokens, Voice, phone::page_margin};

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
        .filter(|title| !title.trim().is_empty());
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
                .child(status(&format!("Read-only · {}", connection(seen)), t)),
        )
        .children(open_terminal(desk, id, Size::SMALL, t));
    session_view::diagram::prepare(desk);
    col()
        .key(format!("opencode-{id}"))
        .role("region")
        .label("OpenCode timeline")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.roles.layer.ground.paint())
        .children(refusal(desk, seen, t))
        // A real sticky header lets session-view fade rows underneath it.
        .child(session_view::timeline_area(
            desk,
            p,
            native,
            desk.transcript(native),
            Vec::new(),
            Some(header),
        ))
}

fn connection(seen: Seen<'_>) -> &'static str {
    match seen {
        Seen::Open(Stream::Connecting) => "Connecting…",
        Seen::Open(Stream::Live) => "Live",
        Seen::Open(Stream::Down) | Seen::Looking => "Reconnecting…",
        Seen::Stopped(_) => "Not connected",
    }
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
