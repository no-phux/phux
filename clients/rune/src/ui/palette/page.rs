//! The phone's palette: a page that rises whole as a sheet, its search bar
//! under the grabber every sheet wears and its results below.

use rune::{El, col};

use super::Rows;
use super::header::phone_header;
use crate::desk::Desk;
use crate::desk::phone::dismiss::Away;
use crate::ui::phone;
use crate::ui::tokens::Paint;

/// The page over `results`, `top` under the phone's top inset.
pub(super) fn view(rows: &Rows<'_>, results: El, top: f32) -> El {
    let (desk, t) = (rows.desk, rows.t);
    let page = col()
        .key("palette")
        .w_full()
        .h_full()
        // Room over the search bar for the grabber every sheet wears.
        .pt(top + t.space.s2)
        .fill(t.roles.layer.ground.paint())
        .transition(crate::ui::motion::family::page(t))
        .child(phone::sheet::grabber(top, t))
        .child(phone_header(rows))
        .child(phone::swipe_list(desk, results, Away::Palette));
    // A swipe down, from its top, lowers it as Cancel does, clipped above
    // the key bar that ends the holder.
    let page = phone::swipeable(desk, page, Away::Palette, t);
    // The room it fills, above the key bar, is where its menus place. It
    // enters with no effect of its own, leaving the rise to the page.
    let room = rune::el()
        .w_full()
        .h_full()
        .transition(rune::Transition::none())
        .on_layout(|d: &mut Desk, rect| d.pointer.window = [rect[2], rect[3]])
        .child(page);
    // The page covers the terminal whole, so it needs no dim; it rises
    // opaque in a holder that does not fade it.
    phone::sheet::holder(
        "palette-scrim",
        "Command palette",
        Desk::close_palette,
        None,
        t,
        room,
    )
}
