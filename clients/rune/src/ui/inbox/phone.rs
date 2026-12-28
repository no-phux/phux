//! A phone's Inbox on the list grid every phone page shares: one grouped
//! card on the page margin, each item a row of it, inset hairlines between
//! them, and an item's state beside who asks.

use rune::{El, col, el, row, text};

use super::{Desk, Item, Rule, Surface, Tokens, item_key};
use crate::desk::phone::dismiss::Away;
use crate::ui::tokens::{Paint, Voice};

/// `rows`, one per item of `items`, as one grouped card on the page margin:
/// the first and last rows take its corners, so a picked row's wash fills
/// to its edge, and a hairline inset as a row's content is runs between.
/// The card itself is the list whose rows grow in and close out (Rune
/// eases only a growth column's own children), so its foot eases with them.
pub(super) fn list(items: &[Item], rows: Vec<El>, t: &Tokens) -> El {
    let s = &t.space;
    let r = t.radius.lg;
    let last = rows.len().saturating_sub(1);
    let mut card = col()
        .key("inbox-list")
        .role("list")
        .label("Inbox")
        .growth(crate::ui::motion::rows(t))
        .w_full()
        .radius(r)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint());
    for (index, (item, row)) in items.iter().zip(rows).enumerate() {
        if index > 0 {
            let rule = Rule::Muted.inset(s.s4, t);
            card = card.child(rule.key(format!("{}-rule", item_key(item))));
        }
        let top = if index == 0 { r } else { 0.0 };
        let bottom = if index == last { r } else { 0.0 };
        card = card.child(row.corners([top, top, bottom, bottom]).continuous_corners());
    }
    col()
        .w_full()
        .px(crate::ui::tokens::phone::page_margin())
        .py(s.s2)
        .child(card)
}

/// The list, which a swipe on a phone closes with its sheet.
pub(super) fn swiped(desk: &Desk, list: El) -> El {
    crate::ui::phone::swipe_list(desk, list, Away::Inbox)
}

/// The sheet of a computer over protocol 2, when that is on the phone.
#[cfg(feature = "line2")]
pub(super) fn over_server(desk: &Desk, top: f32, t: &Tokens) -> Option<El> {
    let drawer = crate::ui::phone::server::inbox::drawer(desk, t)?;
    Some(sheet(desk, drawer, top, t))
}

/// The phone's Inbox as a sheet: `drawer` under the top inset `top` on
/// the page ground its grouped card is raised from (as Pane actions'
/// is), rising whole over a scrim that fades in under it and lowered by
/// its Close as by a swipe. Its grabber says it pulls down while it does:
/// never with a reply typed, which a swipe would discard. Last, out of
/// flow, so it comes and goes without moving what the fields are known by.
pub(super) fn sheet(desk: &Desk, drawer: El, top: f32, t: &Tokens) -> El {
    let grabber = desk
        .swipes(Away::Inbox)
        .then(|| crate::ui::phone::sheet::grabber(top, t));
    let drawer = drawer
        .pt(top)
        .transition(crate::ui::motion::family::page(t))
        .children(grabber);
    // A phone's sheet is its own edge.
    let drawer = Surface::page(t).dress(drawer, t);
    let drawer = crate::ui::phone::swipeable(desk, drawer, Away::Inbox, t);
    let room = (crate::ui::phone::sheet::place(row()).w_full().h_full())
        .child(el().grow(1.0))
        .child(drawer);
    crate::ui::phone::sheet::holder(
        "inbox-scrim",
        "Inbox",
        Desk::close_inbox,
        Some((desk, Away::Inbox)),
        t,
        room,
    )
    .children(home_foot(desk, t))
}

/// The sheet's ground carried on under the drawn phone's home indicator
/// room, so the sheet reaches the screen's bottom edge rather than the
/// terminal showing as a band under it. It rises, lowers and follows a
/// swipe as the sheet does. A native host's safe area is the system's,
/// outside the app's surface, and has none.
fn home_foot(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.native.is_some() {
        return None;
    }
    // The drawn keyboard's home room (`phone::keyboard`) while it is down;
    // the keyboard paints over it while it is up.
    let foot = el()
        .key("inbox-home")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(t.space.s5)
        .fill(t.roles.layer.ground.paint())
        .transition(crate::ui::motion::family::page(t))
        .inert()
        .a11y_hidden();
    Some(crate::ui::phone::swipeable(desk, foot, Away::Inbox, t))
}

/// An item's top line on a phone: its mark, who asks, and its state beside
/// the name (`Claude · needs you`), the state wrapping under the name only
/// where one line cannot hold both. The name is read whole, wrapping
/// rather than cut, at arm's length.
pub(super) fn header(icon: El, name: String, detail: &str, spinner: Option<El>, t: &Tokens) -> El {
    let s = &t.space;
    let name = text(name)
        .font(t.ty.label.medium())
        .color(t.roles.text.text.paint())
        .min_w(0.0)
        .wrap();
    let detail = text(format!("· {detail}"))
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
        .min_w(0.0)
        .wrap();
    let mark = row().min_h(t.ty.label.line_px()).items_center().child(icon);
    row().w_full().gap(s.s2).items_start().child(mark).child(
        row()
            .grow(1.0)
            .min_w(0.0)
            .flex_wrap()
            .gap(s.s1)
            .items_center()
            .child(name)
            .children(spinner)
            .child(detail),
    )
}
