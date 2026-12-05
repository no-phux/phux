//! A pane's title row, as Rex draws one over each pane of a split: the
//! pane's identity glyph and name, then its split, zoom and close, muted
//! on the trailing edge. A lone pane has none: the title bar already names
//! it, and its terminal runs to the window's edge (`END_STATE`, "Window").
//! The pane with the keyboard takes the current wash on its row and body
//! ink on its name, beside its wider edge.

use phux_client_core::layout::SplitDir;
use phux_config_core::rune::TitleBar;
use phux_protocol::ids::ResourceId;
use rune::{Color, El, row, text};
use rune_kit::{IconButton, IconButtonVariant};

use super::super::controls::return_to_terminal_on_click;
use super::super::{Paint, Tokens, element_keys, icons, tile, tip, under_pointer};
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::ui::tokens::Voice;

/// Whether `desk` draws pane headers: on a desktop, over a split's panes
/// and over a zoomed one, whose header is the way back to the split.
pub(super) const fn shows(desk: &Desk, several: bool) -> bool {
    desk.phone.is_none() && (several || desk.connection.zoomed.is_some())
}

/// Whether the header floats over its pane instead of taking a row: with
/// "Show toolbar on hover" chrome waits for the pointer, and revealing it
/// never changes a terminal's bounds.
pub(super) fn floats(desk: &Desk) -> bool {
    desk.settings.title_bar == TitleBar::Hover
}

/// `id`'s header; `focused` when the pane has the keyboard.
pub(super) fn view(desk: &Desk, id: &ResourceId, focused: bool, t: &Tokens) -> El {
    let s = &t.space;
    let presentation = desk.addressable_of(id).map(|a| a.presentation(desk));
    let name = (presentation.as_ref()).map_or_else(|| id.to_string(), |p| p.name.clone());
    let wash = if focused {
        t.roles.wash.current.paint()
    } else {
        Color::TRANSPARENT
    };
    let ground = t.roles.layer.ground.paint();
    let glyph = presentation.map(|p| {
        tile::mark(
            &p.identity,
            desk.activities.mark(id),
            ground,
            t.icon.size.sm,
            t,
        )
    });
    let ink = if focused {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    let zoomed = desk.connection.zoomed.is_some();
    let (zoom_icon, zoom_name) = if zoomed {
        (&icons::UNZOOM, "Show all panes")
    } else {
        (&icons::ZOOM, "Zoom pane")
    };
    let (split, zoom, close) = (id.clone(), id.clone(), id.clone());
    let actions = row()
        .gap(s.s0_5)
        .items_center()
        .child(tip(
            &desk.features.keys,
            action(
                &icons::SPLIT_RIGHT,
                "Split right",
                "split",
                id,
                t,
                move |d| {
                    d.focus_pane(&split);
                    d.split(SplitDir::Horizontal);
                },
            ),
            "Split right",
            Shortcut::SplitRight,
        ))
        .child(tip(
            &desk.features.keys,
            action(zoom_icon, zoom_name, "zoom", id, t, move |d| {
                d.focus_pane(&zoom);
                d.toggle_zoom();
            }),
            zoom_name,
            Shortcut::ZoomPane,
        ))
        .child(tip(
            &desk.features.keys,
            action(&icons::CLOSE, "Close pane", "close", id, t, move |d| {
                d.close_resource(close.clone());
            }),
            "Close pane",
            Shortcut::CloseTerminal,
        ));
    let header = row()
        .key(element_keys::pane_header(id))
        .w_full()
        .h(t.list.pane_header_h)
        .pl(s.s2)
        .pr(s.s1)
        .gap(s.icon_gap)
        .items_center()
        .fill(wash)
        .children(glyph)
        .child(
            text(name)
                .font(t.ty.caption.medium())
                .color(ink.paint())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(actions);
    if floats(desk) {
        // Over the pane's first row, on the pane's own ground so the row's
        // text never shows through, and only while the pointer is on the
        // pane; its edge still says which pane has the keyboard.
        under_pointer(
            header
                .fill(ground)
                .pin(Some(0.0), Some(0.0), Some(0.0), None),
        )
    } else {
        header
    }
}

/// One of the header's muted controls: the kit's ghost icon button, which
/// washes under the pointer, keyed by what it does and its pane. A click
/// hands the keyboard back to the terminal.
fn action(
    glyph: &'static rune::Icon,
    name: &'static str,
    what: &str,
    id: &ResourceId,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(name)
        .on_press_tx(move |d: &mut Desk, tx| {
            press(d);
            return_to_terminal_on_click(tx);
        })
        .build(&t.kit)
        .key(format!("pane-{what}-{id}"))
        .cursor(rune::Cursor::Pointer)
}
