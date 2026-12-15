//! Find on a phone: docked right above the key bar, under the thumb, never
//! over the terminal's text. The query gets the full width; its count,
//! older/newer matches and Done share the touch row underneath.
//! It rises from behind the key bar as a sheet does and leaves the same
//! way. The desktop's toolbar keeps its place over the pane.
use rune::{El, col, row, text};

use super::{Look, glyph, icons, round_target, surface, touchable};
use crate::desk::Desk;
use crate::ui::overlay::find_editor;
use crate::ui::tokens::{Paint, Voice};

pub(super) fn view(desk: &Desk, p: &Look) -> Option<El> {
    let shown = desk.connection.shown.as_ref()?;
    let find = (desk.connection.find.as_ref()).filter(|f| f.terminal == shown.resource)?;
    let s = &p.space;
    let r = &p.roles;
    let query = &desk.connection.find_query;
    let miss = find.index.is_none() && !query.text.is_empty();
    let count = if miss { r.status.failed } else { r.text.dim };
    let field_face = field(desk, miss, p);
    // With no matches, the arrows cannot navigate. Offer a way out in their
    // existing slot, without narrowing the query or taking more terminal space.
    let steps = if miss {
        clear(p)
    } else {
        steps(!query.text.is_empty(), p)
    };
    let done = done(p);
    Some(
        col()
            .key("phone-find")
            .w_full()
            .px(s.s3)
            .py(s.s2)
            .gap(s.s1)
            .label("Find in terminal")
            .on_key(|d: &mut Desk, event, tx| {
                event.key == rune::Key::Escape && d.find_key(event, tx)
            })
            .transition(super::motion::sheet(p))
            .child(field_face)
            .child(
                row()
                    .w_full()
                    .gap(s.s2)
                    .items_center()
                    .child(
                        text(find.status(&query.text))
                            .key("phone-find-count")
                            .role("status")
                            .font(p.phone.caption.figures())
                            .color(count.paint())
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(steps)
                    .child(done),
            ),
    )
}

/// The query's full-width field, outlined in failure on a `miss`.
fn field(desk: &Desk, miss: bool, p: &Look) -> El {
    let s = &p.space;
    let r = &p.roles;
    let font = p.phone.lead;
    let line = font.line_px();
    let field = find_editor(desk, miss, font, p)
        // The field centres its line by its padding, as the palette's does.
        .py(((s.touch_min - line) / 2.0).max(s.s2));
    let field_face = row()
        .key("phone-find-field")
        .w_full()
        .min_w(0.0)
        .min_h(s.touch_min)
        .pl(s.s3)
        .pr(s.s3)
        .gap(s.s2)
        .items_center()
        .radius(p.radius.full)
        .child(glyph(&icons::SEARCH, p.icon.size.md, r.text.dim.paint()).a11y_hidden())
        .child(field);
    let field_face = surface(field_face, p);
    if miss {
        field_face.border(s.hairline, r.status.failed.paint())
    } else {
        field_face
    }
}

/// Older and newer match, live while there is a query.
fn steps(enabled: bool, p: &Look) -> El {
    surface(
        row()
            .gap(p.space.s2)
            .radius(p.radius.full)
            .child(step(
                "phone-find-older",
                "Older match",
                &icons::ARROW_UP,
                -1,
                enabled,
                p,
            ))
            .child(step(
                "phone-find-newer",
                "Newer match",
                &icons::ARROW_DOWN,
                1,
                enabled,
                p,
            )),
        p,
    )
}

/// Clear the query, in the arrows' slot.
fn clear(p: &Look) -> El {
    let s = &p.space;
    surface(
        touchable(
            row()
                .key("phone-find-clear")
                .role("button")
                .label("Clear search")
                .focusable(true)
                .keeps_text_selection()
                .w(s.touch_min + s.s2 + s.touch_min)
                .min_h(s.touch_min)
                .radius(p.radius.full)
                .center(),
            p,
        )
        .on_press(Desk::clear_find_search)
        .child(
            text("Clear")
                .font(p.phone.body.semibold())
                .color(p.roles.accent.accent_text.paint())
                .a11y_hidden(),
        ),
        p,
    )
}

/// Done: close find and drop the keyboard.
fn done(p: &Look) -> El {
    let s = &p.space;
    touchable(
        row()
            .key("phone-find-done")
            .role("button")
            .label("Close find")
            .focusable(true)
            .keeps_text_selection()
            .min_w(s.touch_min)
            .min_h(s.touch_min)
            .px(s.s2)
            .radius(p.radius.full)
            .center(),
        p,
    )
    .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
        d.close_find();
        tx.blur();
    })
    .child(
        text("Done")
            .font(p.phone.body.semibold())
            .color(p.roles.accent.accent_text.paint())
            .a11y_hidden(),
    )
}

fn step(
    key: &'static str,
    name: &'static str,
    icon: &'static rune::Icon,
    by: isize,
    enabled: bool,
    p: &Look,
) -> El {
    let ink = if enabled {
        p.roles.text.text
    } else {
        p.roles.text.faint
    };
    let button = round_target(key, name, p)
        .role("button")
        // An unavailable button still owns its painted area: a tap must not
        // fall through to the terminal or dismiss the query's keyboard.
        .hit()
        .focusable(true)
        .child(glyph(icon, p.icon.size.lg, ink.paint()))
        .keeps_text_selection()
        .disabled(!enabled);
    if enabled {
        button.on_press(move |d: &mut Desk| d.step_find(by))
    } else {
        button.cursor(rune::Cursor::Default)
    }
}
