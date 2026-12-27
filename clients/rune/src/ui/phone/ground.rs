//! The colours the phone stands on: the terminal's own ground, and the tokens
//! that read on it.

use std::rc::Rc;

use rune::Color;

use super::Look;
use crate::desk::Desk;
use crate::desk::phone::navigation::Page;
use crate::ui::tokens::phone::Scale;
use crate::ui::tokens::{GlassSurface, Paint, Tokens};

/// The terminal's own ground runs under everything, as on a phone. Before
/// a terminal is on screen, use the same theme the runtime will give its
/// first frame. A program may supply its own background once it arrives.
pub(super) fn terminal_ground(desk: &Desk) -> Color {
    #[cfg(feature = "line2")]
    if let Some(ground) = super::two::ground(desk) {
        return ground;
    }
    let frame = desk
        .connection
        .client
        .as_ref()
        .zip(desk.connection.shown.as_ref())
        .and_then(|(client, shown)| client.acquire_view(shown.view?));
    frame.map_or_else(
        || {
            let [r, g, b] = desk.terminal_theme().background;
            crate::grid::color(phux_client_runtime::publication::Rgb { r, g, b })
        },
        |frame| crate::grid::background(&frame),
    )
}

/// A phone shows one surface at a time, so its sheets and pages take the
/// chosen theme's tokens, or with none the terminal ground's mode, never
/// the system appearance: a light-mode phone would otherwise open white
/// sheets over a dark terminal. Pages are free of the grid's text cap.
pub(in crate::ui) fn page_look(desk: &Desk) -> Look {
    Look::new(page_tokens(desk))
}

/// [`page_look`]'s tokens, also the handset shell's.
pub(super) fn page_tokens(desk: &Desk) -> Rc<Tokens> {
    let theme = desk.theme();
    let dark = theme.map_or_else(|| Tokens::dark_ground(terminal_ground(desk)), |t| t.dark);
    Tokens::for_phone(desk, dark, theme, Scale::Free)
}

/// The controls beside the terminal: their mode is the ground's, so they
/// read on the terminal they sit beside; a theme of that mode colours
/// them. Capped beside the grid.
pub(in crate::ui) fn ground_look(desk: &Desk) -> Look {
    let dark = Tokens::dark_ground(terminal_ground(desk));
    Look::new(Tokens::for_phone(
        desk,
        dark,
        desk.theme(),
        Scale::GridCapped,
    ))
}

/// What stands at the screen's edges.
pub(super) fn edge_fill(desk: &Desk, p: &Look) -> Color {
    if desk.settings_open {
        return p.roles.layer.raised.paint();
    }
    match desk.phone_page() {
        // The switcher is opaque. Only the drawer and Actions use the
        // navigation tint; continuing it outside the switcher leaves a seam.
        Some(Page::Sessions | Page::Actions) => {
            let tint = p.glass_tint_layer();
            if p.glass(GlassSurface::PhoneBar, tint).is_some() {
                tint.paint()
            } else {
                p.roles.layer.ground.paint()
            }
        }
        Some(Page::Switcher) => p.roles.layer.ground.paint(),
        None => terminal_ground(desk),
    }
}

/// The phone's edge colour, for a native host to continue under the status
/// bar and home indicator it keeps outside the surface.
pub(crate) fn edge_color(desk: &Desk) -> Color {
    edge_fill(desk, &page_look(desk))
}
