//! The session menu at the head of a folded sidebar's tab strip: the
//! session on screen by name, with the needs-you dot while any session
//! waits on you, and a menu (kit `Menu`) of every session in the sidebar's
//! order, each led by the tile its terminals' loudest state badges, that
//! switches to the one picked. A docked sidebar is the session list, so
//! the menu shows only while it is folded.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use rune::{El, text};
use rune_kit::{Menu, MenuItem};

use super::super::state_marks::{Counts, attention_dot, loudest, spoken};
use super::super::tile::tile;
use super::super::{Paint, Pressable, Tokens, icons, kit_overlay};
use crate::activity::Mark;
use crate::addressable::{Addressable, Identity};
use crate::desk::Desk;
use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::TABS;

/// The menu's key; its trigger is `session-menu-trigger`, the button in
/// it [`BUTTON`].
pub(crate) const KEY: &str = "session-menu";
pub(crate) const BUTTON: &str = "session-switch";

/// One session as the menu lists it.
struct Listed {
    name: String,
    current: bool,
    identity: Identity,
    mark: Mark,
    counts: Counts,
}

/// Every session the sidebar lists, in its order, with what its
/// terminals say, looking resources up in the strip's one `all` map.
fn listed(desk: &Desk, all: &HashMap<&ResourceId, &Addressable>) -> Vec<Listed> {
    let Some(topology) = desk.connection.topology.as_ref() else {
        return Vec::new();
    };
    let current = desk.selected_session_name();
    let unknown = || Identity::kind(phux_protocol::ids::ResourceKind::Unknown { tag: 0 });
    (desk.ordered_sessions().into_iter())
        .map(|session| {
            let panes: Vec<(&ResourceId, Mark)> = (topology.panes.iter())
                .filter(|pane| pane.session_id == session.id)
                .map(|pane| (&pane.terminal_id, desk.activities.mark(&pane.terminal_id)))
                .collect();
            let mark = loudest(panes.iter().map(|(_, mark)| *mark)).unwrap_or(Mark::None);
            let mut counts = Counts::default();
            for (_, m) in panes.iter().filter(|(_, m)| m.needs_you()) {
                counts.add(*m);
            }
            // The tile is the loudest terminal's, else the first's.
            let lead = (panes.iter())
                .find(|(_, m)| *m == mark && mark != Mark::None)
                .or_else(|| panes.first());
            let identity = lead
                .and_then(|(id, _)| all.get(id))
                .map_or_else(unknown, |r| r.presentation(desk).identity);
            Listed {
                current: current.as_deref() == Some(session.name.as_str()),
                name: session.name.clone(),
                identity,
                mark,
                counts,
            }
        })
        .collect()
}

/// Every session's needs-you count together: the button's dot.
fn waiting(sessions: &[Listed]) -> Counts {
    Counts {
        needs_you: sessions.iter().map(|s| s.counts.needs_you).sum(),
        ..Counts::default()
    }
}

/// How wide the button is for `name`: its words whole up to the least an
/// active tab keeps, so the tabs after it are budgeted to the point.
fn width(name: &str, dot: bool, t: &Tokens) -> f32 {
    let s = &t.space;
    let (words, _) = rune::text::measure(name, &[], t.ty.label.medium(), None);
    let dot = if dot {
        super::super::state_marks::dot_size(t) + s.s1
    } else {
        0.0
    };
    let chrome = s.s2 + dot + s.s1 + t.icon.size.sm + s.s1;
    (words + chrome)
        .ceil()
        .clamp(s.pointer_min, TABS.active_least)
}

/// The session menu and its width, while the sidebar is folded and a
/// session is on screen.
pub(super) fn view(
    desk: &Desk,
    t: &Tokens,
    all: &HashMap<&ResourceId, &Addressable>,
) -> Option<(El, f32)> {
    if !desk.tabs_folded() {
        return None;
    }
    let sessions = listed(desk, all);
    let here = sessions.iter().find(|s| s.current)?;
    let s = &t.space;
    let r = &t.roles;
    let waits = waiting(&sessions);
    let said = if waits.needs_you > 0 {
        format!("Session: {}, needs you", here.name)
    } else {
        format!("Session: {}", here.name)
    };
    let wide = width(&here.name, waits.needs_you > 0, t);
    let button = Pressable::pressable(rune::row(), t)
        .key(BUTTON)
        .w(wide)
        .h(s.pointer_min)
        .pl(s.s2)
        .pr(s.s1)
        .gap(s.s1)
        .radius(t.radius.xs)
        .continuous_corners()
        .items_center()
        .role("button")
        .focusable(true)
        .expanded(desk.pointer.session_menu)
        .label(said)
        .help("Switch session")
        .on_press(|d: &mut Desk| d.toggle_session_menu())
        .children(attention_dot(waits, t))
        .child(
            text(here.name.clone())
                .font(t.ty.label.medium())
                .color(r.text.text.paint())
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .a11y_hidden(),
        )
        .child(
            rune::icon(&icons::CHEVRON, t.icon.size.sm)
                .color(r.text.dim.paint())
                .a11y_hidden(),
        );
    let ground = r.layer.raised.paint();
    let mut menu = Menu::new(KEY)
        .label("Sessions")
        .trigger(button)
        .open(desk.pointer.session_menu)
        .min_width(TABS.widest)
        .on_close(|d: &mut Desk| d.pointer.session_menu = false);
    for session in sessions {
        let name = session.name.clone();
        let mut item = MenuItem::new(session.name.clone())
            .key(format!("session-menu-{}", session.name))
            .lead(tile(&session.identity, session.mark, 0, ground, t))
            .a11y_label(spoken(&session.name, session.mark, t))
            .checked(session.current)
            .on_select(move |d: &mut Desk| d.pick_session_menu(&name));
        if session.counts.needs_you > 0 {
            item = item.badge(session.counts.needs_you.to_string());
        }
        menu = menu.item(item);
    }
    let mut layer = Vec::new();
    let anchor = menu.build(&t.kit, &mut layer);
    for overlay in layer {
        kit_overlay(overlay);
    }
    Some((anchor, wide))
}
