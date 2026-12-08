//! While a pane is scrolled back into history: a rail that shows where, and
//! a pill back to the live tail.
//!
//! The rail fades in as history first shows and out as the live tail
//! returns. Its thumb moves with the history it shows, the part of a row a
//! trackpad or a wheel's travel draws included (`desk::mouse::rail`), so it
//! glides with the text rather than stepping a row at a time. It widens
//! under the pointer, and a drag on it scrubs history; a press beside the
//! thumb pages toward the pointer. Keyboard users have the page keys and
//! the pill, so the rail stays out of the accessibility tree. On the phone
//! the rail lies over the grid's last points and only shows: a finger
//! there scrolls history and selects as anywhere else on the grid.

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::{El, el};
use rune_kit::{Button, ButtonVariant};

use super::{Edging, Glass, Ground, Surface, pop};
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tier, Tokens};
use crate::ui::{icons, motion, terminal_padding};

/// The pill's words: how much arrived while you were back in history.
fn live_words(unread: u64) -> String {
    match unread {
        0 => "Back to live".to_owned(),
        1 => "1 new line".to_owned(),
        n => format!("{n} new lines"),
    }
}

/// Where the viewport sits in history, and a pill back to the live tail,
/// only while scrolled back. The pill is a button: the primary fill while
/// lines wait, quiet otherwise.
pub(in crate::ui) fn history(
    desk: &Desk,
    id: &ResourceId,
    frame: &GridFrame,
    area: [f32; 2],
    t: &Tokens,
) -> Vec<El> {
    let bar = frame.scrollbar;
    if bar.at_tail() || bar.total == 0 {
        return Vec::new();
    }
    vec![rail(desk, id, area, t), pill(desk, id, t)]
}

/// The track down the grid's trailing edge and the thumb on it.
fn rail(desk: &Desk, id: &ResourceId, area: [f32; 2], t: &Tokens) -> El {
    let s = &t.space;
    let least = s.s6;
    let thumb = desk.rail_thumb(id, least);
    let (len, top) = thumb.map_or((area[1], 0.0), |thumb| (thumb.len, thumb.top));
    let rail_w = if desk.rail_hovered(id) { s.s2 } else { s.s1 };
    let pad = terminal_padding(desk);
    // On the phone the rail sits just inside the grid's trailing edge.
    let center = if pad == 0.0 { -s.s1 / 2.0 } else { pad / 2.0 };
    // The hit area is wider than the thumb, so a pointer can find it.
    let hit_w = s.s3;
    let thumb = el()
        .key(format!("rail-{id}"))
        .absolute((hit_w - rail_w) / 2.0, 0.0)
        .w(rail_w)
        .h(len)
        .offset(0.0, top)
        .radius(t.radius.full)
        .fill(t.roles.border.strong.paint());
    let track = el()
        .key(format!("rail-hit-{id}"))
        .absolute(pad + area[0] + center - hit_w / 2.0, pad)
        .w(hit_w)
        .h(area[1])
        .a11y_hidden()
        .child(motion::rail_thumb(thumb, t))
        .transition(motion::fade(t));
    // On the phone the rail lies over the grid's last points, where a
    // finger scrolls and selects: it only shows.
    if desk.phone.is_some() {
        return track.inert();
    }
    let (hovered, dragged) = (id.clone(), id.clone());
    track
        .cursor(rune::Cursor::Default)
        .on_hover_change(move |d: &mut Desk, inside, _| d.hover_rail(&hovered, inside))
        .on_drag(move |d: &mut Desk, drag, _| d.rail_drag(&dragged, drag, least))
}

/// The way back to the live tail, counting what arrived meanwhile.
fn pill(desk: &Desk, id: &ResourceId, t: &Tokens) -> El {
    let s = &t.space;
    let pad = terminal_padding(desk);
    let unread = desk.unread_rows(id);
    let target = id.clone();
    let variant = if unread > 0 {
        ButtonVariant::Submit
    } else {
        ButtonVariant::GhostMuted
    };
    let pill = Button::new(live_words(unread))
        .variant(variant)
        .icon(&icons::ARROW_DOWN)
        .on_press(move |d: &mut Desk| d.follow_live(&target))
        .build(&t.kit)
        .key(format!("live-{id}"))
        .pin(None, None, Some(pad + s.s2), Some(pad + s.s2))
        .transition(pop(t));
    // Unread, the pill is the accent's own button; read, it is floating
    // glass over the history it brings you back from.
    let pill = if unread == 0 {
        let overlay = t.roles.layer.overlay;
        Surface::new(Tier::Floating)
            .ground(Ground::glass(
                Glass::Floating,
                overlay,
                desk.phone.is_some(),
            ))
            .edge(Edging::Sheen)
    } else {
        Surface::new(Tier::Floating).edge(Edging::Shadow)
    }
    .dress(pill, t);
    pill.min_h(t.touch_min()).min_w(t.touch_min())
}
