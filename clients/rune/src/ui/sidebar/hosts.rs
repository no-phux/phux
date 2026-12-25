//! A machine's heading and another machine's session line. A dot in the
//! machine's colour leads each; a heading's dot also says when the way to
//! that machine is not up.

use rune::{El, el, text};

use super::super::element_keys;
use super::super::state_marks::{attention_count, dot_size};
use super::super::{ListRow, Paint, Pressable, Rhythm, Tokens, motion};
use super::heading::{Level, disclosure};
use crate::desk::Desk;
use crate::host_color;
use crate::machines::Glance;
use crate::ui::tokens::Voice;
use phux_design::State;

/// How the way to a machine stands, where it is not simply up: still
/// coming up past the wait anyone notices, or down. Its word finishes the
/// heading's name for a screen reader (`studio, reconnecting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Health {
    pub(super) state: State,
    pub(super) word: &'static str,
}

impl Health {
    /// A machine the hub relays live: down once the hub says it cannot
    /// reach `host`, else as this window's link to the hub stands. A link
    /// coming up says nothing until it has been down past the banner's
    /// delay, so a resync never flickers the ring.
    pub(super) fn relayed(desk: &Desk, host: &str) -> Option<Self> {
        let lost = (desk.connection.topology.as_ref())
            .is_some_and(|t| t.unreachable_satellites.iter().any(|h| h.as_str() == host));
        if lost {
            return Some(Self::OFFLINE);
        }
        match desk.link_state() {
            State::Working if desk.connection_wait_is_slow() => Some(Self {
                state: State::Working,
                word: "reconnecting",
            }),
            State::Failed => Some(Self::OFFLINE),
            _ => None,
        }
    }

    /// A machine whose listing failed.
    pub(super) const OFFLINE: Self = Self {
        state: State::Failed,
        word: "offline",
    };
}

/// A machine's line: open or folded, and how many sessions it holds once
/// known. Its identity dot takes a ring in the state's tone while the way
/// to it is not up: breathing while it comes back, still once it is down.
pub(super) fn host_header(
    label: &str,
    open: bool,
    (count, health): (Option<String>, Option<Health>),
    needs_you: usize,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    let s = &t.space;
    let dim = t.roles.text.dim.paint();
    let dot = host_color::dot(label, dot_size(t), t.roles.layer.sidebar.paint());
    let named = health.map_or_else(
        || label.to_owned(),
        |health| format!("{label}, {}", health.word),
    );
    Level::Host
        .shell(element_keys::host(label), t)
        .pressable(t)
        // In the arrows' list, which press what they reach: pointer only.
        .focusable(false)
        .role("treeitem")
        .expanded(open)
        .label(named)
        .on_press(press)
        .help(Level::Host.fold_help(!open))
        .child(
            el().w(s.s5 + s.s1)
                .center()
                .child(ringed(dot, label, health, t)),
        )
        .child(Level::Host.tree_title(label, t))
        .children(count.map(|count| text(count).font(t.ty.caption.figures()).color(dim)))
        .child(attention_count(needs_you, &t.ty, t))
        .child(disclosure(!open, t))
}

/// `dot` in a box one ring wider, the ring there only while `health`
/// says so: the box holds its size either way, so a ring coming or going
/// never moves the heading. The ring is keyed by its state, so a change
/// crossfades ([`motion::status_mark`]).
fn ringed(dot: El, label: &str, health: Option<Health>, t: &Tokens) -> El {
    let s = &t.space;
    let size = dot_size(t) + 2.0 * (s.s0_5 + s.hairline);
    let ring = health.map(|health| {
        let ink = t.status.state(health.state).tone.ink;
        let ring = el()
            .key(format!("host-ring-{label}-{}", health.word))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(t.radius.full)
            .border(s.hairline, ink)
            .inert()
            .a11y_hidden();
        motion::status_mark(ring, health.state, t)
    });
    el().size(size, size).center().children(ring).child(dot)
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
    let terminals = phux_design::plural("count.panes", glance.terminals).unwrap_or_default();
    // The dot stands in a tile's cell, so the name starts on the column
    // this machine's rows and its heading share, at the rows' rhythm.
    let mark = super::super::tile::cell(t).center().child(host_color::dot(
        label,
        dot_size(t),
        t.roles.layer.sidebar.paint(),
    ));
    let row = ListRow::new(
        format!("glance-{label}-{}", glance.name),
        glance.name.clone(),
        Rhythm::List,
    )
    .leading(mark)
    .role("treeitem")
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

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod tests;
