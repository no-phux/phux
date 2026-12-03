//! A machine's heading and another machine's session line. A dot in the
//! machine's colour leads each.

use rune::{El, el, text};

use super::super::element_keys;
use super::super::state_marks::{attention_count, dot_size};
use super::super::{ListRow, Paint, Pressable, Rhythm, Tokens};
use super::heading::{Level, disclosure};
use crate::desk::Desk;
use crate::host_color;
use crate::machines::Glance;
use crate::ui::tokens::Voice;

/// A machine's line: open or folded, and how many sessions it holds once known.
pub(super) fn host_header(
    label: &str,
    open: bool,
    count: Option<String>,
    needs_you: usize,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    let s = &t.space;
    let dim = t.roles.text.dim.paint();
    let dot = host_color::dot(label, dot_size(t), t.roles.layer.sidebar.paint());
    Level::Host
        .shell(element_keys::host(label), t)
        .pressable(t)
        // In the arrows' list, which press what they reach: pointer only.
        .focusable(false)
        .role("button")
        .expanded(open)
        .label(label.to_owned())
        .on_press(press)
        .help(Level::Host.fold_help(!open))
        .child(el().w(s.s6).center().child(dot))
        .child(Level::Host.title(label, t))
        .children(count.map(|count| text(count).font(t.ty.caption.figures()).color(dim)))
        .child(attention_count(needs_you, &t.ty, t))
        .child(disclosure(!open, t))
}

/// A session on another machine, set in under its machine's heading.
/// Pressing it moves the window there, unless that machine's only route
/// is ssh: then there is nothing to press, so no Tab stop either.
pub(super) fn glance_row(
    host: Option<String>,
    label: &str,
    glance: &Glance,
    dial: bool,
    t: &Tokens,
) -> El {
    let terminals = phux_design::plural("count.terminals", glance.terminals).unwrap_or_default();
    // The dot's cell stands as tall as a mark, so it sits on the title's line.
    let mark = el()
        .w(t.icon.grid)
        .h(t.space.pointer_min)
        .center()
        .child(host_color::dot(
            label,
            dot_size(t),
            t.roles.layer.sidebar.paint(),
        ));
    let row = ListRow::new(
        format!("glance-{label}-{}", glance.name),
        glance.name.clone(),
        Rhythm::List,
    )
    .indent(t.space.s5)
    .leading(mark)
    .trailing(
        text(terminals.clone())
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .a11y_hidden(),
    )
    .description(terminals);
    if !dial {
        return row.build(t);
    }
    let session = glance.name.clone();
    row.on_press_tx(move |d: &mut Desk, tx| {
        d.open_on(host.clone(), session.clone());
        super::return_from_sidebar(d, tx);
    })
    .build(t)
}
