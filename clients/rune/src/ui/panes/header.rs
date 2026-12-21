//! A pane's title row, as Rex draws one over each pane of a split: the
//! pane's identity glyph and name, then its split, zoom and close, muted
//! on the trailing edge. A lone pane has none: the title bar already names
//! it, and its terminal runs to the window's edge (`END_STATE`, "Window").
//! The pane with the keyboard takes the current wash on its row and body
//! ink on its name, beside its wider edge.

use phux_client_core::layout::SplitDir;
use phux_config_core::rune::TitleBar;
use phux_protocol::ids::ResourceId;
use rune::{Color, El, el, row, text};
use rune_kit::{IconButton, IconButtonVariant};

use super::super::controls::return_to_terminal_on_click;
use super::super::{Paint, Tokens, element_keys, icons, motion, tile, tip, under_pointer};
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::ui::tokens::Voice;

/// Without a header, float the switch outside the measured grid. The whole
/// corner takes hits so hovering the selected half keeps the switch visible.
pub(super) fn corner(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let control = crate::features::pane_control(desk, id, t)?;
    Some(
        row()
            .pin(None, Some(0.0), Some(0.0), None)
            .padding(t.space.s2)
            .hit()
            .hover_group()
            .child(under_pointer(control)),
    )
}

/// Whether `desk` draws pane headers: on a desktop, over a split's panes
/// and over a zoomed one, whose header is the way back to the split.
pub(super) const fn shows(desk: &Desk, several: bool) -> bool {
    desk.phone.is_none() && (several || desk.connection.zoomed.is_some())
}

/// Whether the header floats over its pane instead of taking a row: with
/// "Show toolbar on hover" chrome waits for the pointer, and revealing it
/// never changes a terminal's bounds.
pub(super) fn floats(desk: &Desk) -> bool {
    desk.title_bar() == TitleBar::Hover
}

/// `id`'s header; `focused` when the pane has the keyboard.
pub(super) fn view(desk: &Desk, id: &ResourceId, focused: bool, t: &Tokens) -> El {
    let s = &t.space;
    let presentation = desk.addressable_of(id).map(|a| a.presentation(desk));
    let known = presentation.is_some();
    let wash = if focused {
        t.roles.wash.current.paint()
    } else {
        Color::TRANSPARENT
    };
    let ground = t.roles.layer.ground.paint();
    // The glyph's place stands before its details arrive, so the name
    // beside it never shifts; the glyph fades in there with the name.
    let glyph = presentation.as_ref().map(|p| {
        let mark = tile::mark(
            &p.identity,
            desk.activities.mark(id),
            ground,
            t.icon.size.sm,
            t,
        );
        motion::turn(mark.key("pane-glyph"), t)
    });
    let name = presentation.map_or_else(|| desk.unnamed_pane(id), |p| p.name);
    let glyph = el()
        .size(t.icon.size.sm, t.icon.size.sm)
        .a11y_hidden()
        .children(glyph);
    let ink = match (known, focused) {
        // A stand-in until the pane's details arrive: quieter than a name.
        (false, _) => t.roles.text.faint,
        (true, true) => t.roles.text.text,
        (true, false) => t.roles.text.dim,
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
        .child(glyph)
        .child(title(name, known, ink.paint(), t))
        .child(actions)
        .children(crate::features::pane_control(desk, id, t));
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

/// The header's name, in one place one line high: the stand-in a pane
/// has before its details arrive and the name that replaces it are keyed
/// apart, so the name crossfades in over it ([`motion::turn`]) rather
/// than popping, and the row never moves.
fn title(name: String, known: bool, ink: Color, t: &Tokens) -> El {
    let key = if known {
        "pane-title"
    } else {
        "pane-title-pending"
    };
    let words = text(name)
        .key(key)
        .font(t.ty.caption.medium())
        .color(ink)
        .truncate()
        .w_full()
        .min_w(0.0);
    motion::turns(
        el().grow(1.0)
            .min_w(0.0)
            .h(t.ty.caption.line_px())
            .items_center()
            .child(motion::turn(words, t)),
    )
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
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
            press(d);
            return_to_terminal_on_click(tx);
        })
        .build(&t.kit)
        .key(format!("pane-{what}-{id}"))
        .cursor(rune::Cursor::Pointer)
}
