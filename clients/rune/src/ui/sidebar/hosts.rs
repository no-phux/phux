//! A machine's heading and another machine's session line. A dot in the
//! machine's colour leads each.

use rune::{El, el, text};
use rune_kit::SidebarRow;

use super::super::{Paint, Tokens, pressable};
use super::{Counts, dot_size, histogram};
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
    pressable(format!("host-{label}"), t)
        .w_full()
        .h(s.row_h)
        // Another machine is a section of its own, not a row of the
        // session above it.
        .mt(s.s3)
        .pl(s.s1)
        .pr(s.s2)
        .gap(s.s2)
        .radius(t.radius.sm)
        .items_center()
        // In the arrows' list, which press what they reach: pointer only.
        .focusable(false)
        .role("button")
        .expanded(open)
        .label(label.to_owned())
        .on_press(press)
        .help(if open {
            "Hide sessions"
        } else {
            "Show sessions"
        })
        .child(el().w(s.s6).center().child(host_color::dot(
            label,
            dot_size(t),
            t.roles.layer.sidebar.paint(),
        )))
        .child(
            text(label.to_owned())
                .font(t.ty.label)
                .color(t.roles.text.text.paint())
                .truncate()
                .grow(1.0),
        )
        .children(count.map(|count| text(count).font(t.ty.caption.figures()).color(dim)))
        .child(histogram(
            Counts {
                needs_you,
                ..Counts::default()
            },
            t,
        ))
        .child(super::outline::chevron(!open, t))
}

/// A session on another machine (kit `SidebarRow`). Pressing it moves the
/// window there, unless that machine's only route is ssh.
pub(super) fn glance_row(
    host: Option<String>,
    label: &str,
    glance: &Glance,
    dial: bool,
    t: &Tokens,
) -> El {
    let terminals = match glance.terminals {
        1 => "1 terminal".to_owned(),
        n => format!("{n} terminals"),
    };
    let mark = el().w(t.icon.grid).center().child(host_color::dot(
        label,
        dot_size(t),
        t.roles.layer.sidebar.paint(),
    ));
    let row = SidebarRow::new(glance.name.clone())
        .avatar(mark)
        .title_style(t.ty.label)
        .trailing(
            text(terminals.clone())
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .a11y_hidden(),
        )
        .height(t.space.row_h);
    let row = if dial {
        let session = glance.name.clone();
        row.on_select(move |d: &mut Desk, tx| {
            d.open_on(host.clone(), session.clone());
            super::return_from_sidebar(d, tx);
        })
    } else {
        row
    };
    let row = row
        .build(&t.kit)
        .key(format!("glance-{label}-{}", glance.name))
        .description(terminals)
        .pl(t.space.s6)
        .radius(t.radius.sm);
    if dial {
        row.cursor(rune::Cursor::Pointer)
    } else {
        // Reached only by ssh: nothing to press, so no Tab stop either.
        row.focusable(false)
    }
}
