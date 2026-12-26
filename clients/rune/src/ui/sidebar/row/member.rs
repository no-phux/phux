//! A split row's members: each pane of the tab, selectable in place.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use rune::{El, Key, el, row, text};

use super::super::super::item::Item;
use super::super::super::state_marks::face;
use super::super::super::{Paint, Tokens, element_keys};
use super::super::return_from_sidebar;
use crate::activity::Mark;
use crate::desk::Desk;

/// Left and Right step through a split's members; either is consumed
/// rather than sent to a terminal behind the list.
pub(super) fn member_keys(row: El, pane: &super::Row<'_>) -> El {
    let members: Vec<_> = (pane.members.iter())
        .map(|m| (m.id.clone(), m.selected))
        .collect();
    let session = pane.session.to_owned();
    row.on_key(move |d: &mut Desk, event, _| {
        let next = match event.key {
            Key::Left => false,
            Key::Right => true,
            _ => return false,
        };
        if let Some(id) = step(&members, next) {
            d.show(&id.clone(), &session);
        }
        true
    })
}

/// The member after (`next`) or before the shown one, round the split.
fn step(members: &[(ResourceId, bool)], next: bool) -> Option<&ResourceId> {
    if members.is_empty() {
        return None;
    }
    let at = members.iter().position(|(_, shown)| *shown).unwrap_or(0);
    let index = if next {
        (at + 1) % members.len()
    } else {
        (at + members.len() - 1) % members.len()
    };
    Some(&members[index].0)
}

#[derive(Hash)]
pub(in crate::ui::sidebar) struct Member {
    pub(in crate::ui::sidebar) id: ResourceId,
    pub(in crate::ui::sidebar) name: String,
    pub(in crate::ui::sidebar) caption: String,
    pub(in crate::ui::sidebar) selected: bool,
    pub(in crate::ui::sidebar) mark: Mark,
}

/// Real split members are directly selectable, not a hidden disclosure. The
/// row owns keyboard focus; Left/Right reach members without another Tab stop.
pub(super) fn member(member: &Member, session: &str, t: &Tokens) -> El {
    let (id, session) = (member.id.clone(), session.to_owned());
    let word = member.mark.word();
    let label = if word.is_empty() {
        member.name.clone()
    } else {
        format!("{} · {word}", member.name)
    };
    let ink = if member.selected {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    let needs_you = member.mark.needs_you() && member.mark != Mark::Done;
    let mark = needs_you.then(|| {
        let f = face(member.mark, t);
        rune::icon(f.icon, t.icon.size.xs.min(t.space.s2))
            .key("sidebar-member-attention")
            .color(f.ink)
            .a11y_hidden()
    });
    let caption = text(member.caption.clone())
        // Selection changes ink and puts down an underline, so it
        // cannot move a neighbour onto another line.
        .font(t.ty.caption)
        .color(ink.paint())
        // A duplicate caption ends with its number.
        .truncate_middle()
        .min_w(0.0)
        .shrink();
    let content = match mark {
        Some(mark) => row()
            .max_w(t.space.s16 + t.space.s2 - t.space.s1)
            .min_w(0.0)
            .gap(t.space.s0_5)
            .items_center()
            .child(mark)
            .child(caption),
        None => caption,
    };
    let base = crate::ui::pressable(element_keys::sidebar_member(&member.id), t)
        .min_w(t.space.pointer_min)
        .min_h(t.space.pointer_min)
        .max_w(t.space.s16 + t.space.s2)
        .px(t.space.s0_5)
        .items_center()
        .radius(t.radius.sm)
        .focusable(false)
        .label(label)
        .help(format!("Open {}", member.name))
        .child(content);
    // Forced colours can give current and neighbouring captions identical ink.
    // Mark the actual shown member without changing its pitch or hit bounds.
    let base = if member.selected {
        base.description_static("Current pane").child(
            el().key("sidebar-current-member")
                .pin(
                    Some(t.space.s0_5),
                    None,
                    Some(t.space.s0_5),
                    Some(t.space.s0_5),
                )
                .h(t.space.hairline)
                .fill(ink.paint())
                .inert()
                .a11y_hidden(),
        )
    } else {
        base
    };
    base.on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
        d.show(&id.clone(), &session);
        return_from_sidebar(d, tx);
    })
}

impl Member {
    /// A split tab's panes as its row's inline members, in its order. Two
    /// with one caption are numbered in that order, never by id. A single
    /// pane has none.
    pub(super) fn inline(desk: &Desk, item: &Item<'_>) -> Vec<Self> {
        if item.members().len() < 2 {
            return Vec::new();
        }
        let shown = desk.shown_resource();
        let mut members: Vec<_> = (item.members().iter())
            .map(|m| {
                let p = m.presentation(desk);
                Self {
                    id: m.id.clone(),
                    caption: p.name.clone(),
                    name: p.name,
                    selected: shown == Some(&m.id),
                    mark: desk.activities.mark(&m.id),
                }
            })
            .collect();
        let mut captions = HashMap::<String, usize>::new();
        for member in &members {
            *captions.entry(member.caption.clone()).or_default() += 1;
        }
        let mut seen = HashMap::<String, usize>::new();
        for member in &mut members {
            if captions[&member.caption] > 1 {
                let n = seen.entry(member.caption.clone()).or_default();
                *n += 1;
                member.caption = format!("{} {n}", member.caption);
            }
        }
        members
    }
}
