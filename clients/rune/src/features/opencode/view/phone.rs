//! Phone-preview chrome around session-view's own scrollable timeline.

use phux_protocol::ids::ResourceId;
use rune::{El, Tx, col, row, text};
use rune_kit::ButtonVariant;
use session_view::{TimelineHost, composer, composer::ComposerHost, dock, palette::Pal};

use super::{Seen, Stream, open_terminal, write_dock};
use crate::desk::Desk;
use crate::features::opencode::compose;
use crate::ui::tokens::{Paint, Tokens, Voice, phone::page_margin};
use crate::ui::{Button, Size, button};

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
    let writes = compose::writable(desk, id);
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
                .child(status(&connection(seen, writes), t)),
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
        .children(writes.then(|| phone_dock(desk, id, native, p, t)).flatten())
}

fn connection(seen: Seen<'_>, writes: bool) -> String {
    let state = match seen {
        Seen::Open(Stream::Connecting) => "Connecting…",
        Seen::Open(Stream::Live) => "Live",
        Seen::Open(Stream::Down) | Seen::Looking => "Reconnecting…",
        Seen::Stopped(_) => "Not connected",
    };
    if writes {
        state.to_owned()
    } else {
        format!("Read-only · {state}")
    }
}

fn phone_dock(desk: &Desk, id: &ResourceId, native: &str, p: &Pal, t: &Tokens) -> Option<El> {
    let phone = desk.phone.as_ref()?;
    let has_request = dock::shown(desk).is_some() || compose::acp_question_open(desk, id);
    Some(
        col()
            .key("opencode-phone-dock")
            .w_full()
            .child(write_dock(desk, id, p, t))
            .children((!has_request).then(|| actions(desk, native, t)))
            .live_offset(phone.ride.lag()),
    )
}

fn actions(desk: &Desk, native: &str, t: &Tokens) -> El {
    let can_send = composer::ready(desk) && !desk.features.opencode.compose.sending(native);
    let size = Size::SMALL.touch(true);
    let send = Button::new("opencode-phone-send", "Send", ButtonVariant::Submit, size)
        .disabled(!can_send)
        .build(t);
    let send = if can_send {
        send.on_press_tx(|d: &mut Desk, tx: &mut Tx| {
            composer::record_send_click(d);
            d.composer_send(tx);
        })
    } else {
        send
    };
    row()
        .w_full()
        .justify_end()
        .px(page_margin())
        .gap(t.space.s2)
        .children(desk.composer_busy().then(|| {
            button(
                "opencode-phone-stop",
                "Stop",
                ButtonVariant::Outline,
                size,
                t,
            )
            .on_press_tx(composer::stop_from_click::<Desk>)
        }))
        .child(send)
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
