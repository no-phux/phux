//! One screen-addressable resource: identity, useful detail and its state
//! as the status ladder draws it (colour, mark and word together).
use rune::{El, col, row, text};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Desk, Look, control, grid};
use crate::activity::Mark;
use crate::addressable::Addressable;
use crate::desk::phone::navigation::Held;
use crate::ui::tokens::{Paint, Voice};
use crate::ui::{element_keys, icons};

/// Where a pane row is listed. Outside its session's card (Needs you,
/// another machine) the detail names its session, and a row listed twice
/// keeps a key of its own in each place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Session,
    NeedsYou,
    Elsewhere,
}

impl Place {
    /// The row's key prefix: a row listed twice keeps a key of its own in
    /// each place.
    const fn key(self) -> &'static str {
        match self {
            Self::NeedsYou => "phone-needs-you-pane",
            Self::Session | Self::Elsewhere => "phone-session-pane",
        }
    }

    /// The current pane's check keeps the key its marker always had.
    const fn current_key(self) -> &'static str {
        match self {
            Self::NeedsYou => "phone-needs-you",
            Self::Session | Self::Elsewhere => "phone-session",
        }
    }
}

pub(super) fn matches(desk: &Desk, resource: &Addressable, words: &[String], tab: &str) -> bool {
    if words.is_empty() {
        return true;
    }
    let kind = resource.work_kind();
    super::inventory::matches(
        words,
        &[
            &resource.session,
            tab,
            &resource.label,
            if words.iter().any(|word| word == kind) {
                kind
            } else {
                ""
            },
            if resource.agent.is_some() {
                resource.mirror
            } else {
                ""
            },
            resource.cwd().unwrap_or_default(),
            desk.activities.agent_name(&resource.id).unwrap_or_default(),
            desk.machines.label(),
        ],
    )
}

pub(super) fn item_rows(
    desk: &Desk,
    item: &crate::ui::item::Item<'_>,
    place: Place,
    query: &[String],
    p: &Look,
) -> Vec<El> {
    if query.is_empty()
        && let (Some(child), [terminal]) = (item.companion, item.members())
    {
        return vec![pair(desk, terminal, child, place, p)];
    }
    let tab = item
        .as_tab()
        .and_then(crate::desk::Tab::given_name)
        .unwrap_or_default();
    item.members()
        .iter()
        .copied()
        .chain(item.companion)
        .filter(|r| matches(desk, r, query, tab))
        .map(|r| resource_row(desk, r, place, p))
        .collect()
}

fn pair(desk: &Desk, terminal: &Addressable, child: &Addressable, place: Place, p: &Look) -> El {
    let current = desk.shown_resource() == Some(&terminal.id);
    let label = format!("Pane · {}", terminal.label);
    let button = target(terminal, place, &label, current, p).center().child(
        rune::icon(&icons::PROMPT, p.icon.size.lg.min(p.space.touch_min / 2.0))
            .color(p.roles.text.text.paint())
            .a11y_hidden(),
    );
    let button = if current {
        crate::ui::lifted(button, p)
    } else {
        button
    };
    pane_row(desk, child, place, p, Some(button))
}

fn target(resource: &Addressable, place: Place, label: &str, current: bool, p: &Look) -> El {
    let (id, session) = (resource.id.clone(), resource.session.clone());
    let agent = resource.agent.clone();
    let held = Held::Pane(id.clone(), session.clone());
    let key = element_keys::phone_pane(&id, place == Place::NeedsYou);
    control(&key, label, p, move |d, _| {
        if agent.is_none() || d.addressable_of(&id).is_some_and(|r| r.agent == agent) {
            d.phone_pick_pane(&id, &session);
        }
    })
    .focus_selected(current)
    .on_secondary_press_local(move |d: &mut Desk, event, tx| {
        d.open_phone_menu(
            held.clone(),
            key.clone(),
            [event.window_x, event.window_y],
            tx,
        );
    })
}

pub(super) fn resource_row(desk: &Desk, resource: &Addressable, place: Place, p: &Look) -> El {
    pane_row(desk, resource, place, p, None)
}

fn pane_row(
    desk: &Desk,
    resource: &Addressable,
    place: Place,
    p: &Look,
    terminal: Option<El>,
) -> El {
    let pane = pane_button(desk, resource, place, p);
    let Some(agent) = &resource.agent else {
        return pane;
    };
    // A split arriving between an accessibility press and its frame can
    // unpair the terminal. Keep the conversation's path across that change,
    // but retire it on rebinding without publishing the native session ID.
    let mut binding = DefaultHasher::new();
    agent.hash(&mut binding);
    let key = format!(
        "phone-agent-{place:?}-{}-{:x}",
        resource.id,
        binding.finish()
    );
    let group = row().key(key).w_full().items_center();
    match terminal {
        Some(button) => group
            .px(p.space.s1)
            .child(button)
            .child(pane.w(0.0).grow(1.0).min_w(0.0)),
        None => group.child(pane),
    }
}

fn pane_button(desk: &Desk, resource: &Addressable, place: Place, p: &Look) -> El {
    let s = &p.space;
    let mark = desk.activities.mark(&resource.id);
    let presentation = resource.presentation(desk);
    let current = desk.shown_resource() == Some(&resource.id);
    let detail = resource_detail(
        desk,
        resource,
        mark,
        &presentation.name,
        presentation.detail,
        p,
    );
    let label = [
        presentation.name.as_str(),
        &resource.session,
        &detail,
        if current { "current pane" } else { "" },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    // Satellite and band rows have no session heading above them. Keep their
    // owning session visible even when two have identically named panes.
    let detail = if place != Place::Session || resource.id.host().is_some() {
        [resource.session.as_str(), &detail]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        detail
    };
    let line = p.phone.body.line_px();
    // The check carries selection without another badge or fill.
    let check = current.then(|| {
        rune::icon(&icons::CHECK, grid::trail_mark(p))
            .key(format!("{}-current-{}", place.current_key(), resource.id))
            .color(p.roles.accent.accent_text.paint())
            .inert()
    });
    let identity = crate::ui::tile::mark(
        &presentation.identity,
        mark,
        grid::card_fill(p),
        grid::glyph(p),
        p,
    )
    .key(format!("{}-glyph-{}", place.key(), resource.id));
    let title = resource_title(presentation.name, current, p).key(format!(
        "{}-title-{}",
        place.key(),
        resource.id
    ));
    let mark =
        grid::lead_slot(identity, line, p).key(format!("{}-mark-{}", place.key(), resource.id));
    let detail = (!detail.is_empty()).then(|| {
        text(detail)
            .font(p.phone.caption)
            .color(p.roles.text.dim.paint())
            .wrap()
            .a11y_hidden()
    });
    let content = resource_content(mark, title, check, detail, p);
    // Picked, it stays pressed while Sessions waits on its pane.
    let picking = desk.phone_picking() == Some(&resource.id);
    let row = target(resource, place, &label, current, p)
        .w_full()
        .gap(s.s2)
        .px(grid::inset(p))
        .py(s.s1)
        // The mark stays on the title's line when the detail wraps under it.
        .items_start()
        .child(content);
    let row = if picking {
        row.fill(p.roles.wash.press.paint())
    } else {
        row
    };
    if current && place == Place::Session {
        where_you_are(row)
    } else {
        row
    }
}

/// At accessibility sizes status gets the full measure below the title,
/// not the narrow space between two scaled marks. Keep every word without
/// making a typical row taller than the keyboard-reduced viewport.
fn resource_content(mark: El, title: El, check: Option<El>, detail: Option<El>, p: &Look) -> El {
    let trail = |mark| grid::trail_slot(mark, p.phone.body.line_px(), p);
    let line = row()
        .w_full()
        .min_w(0.0)
        .gap(p.space.s2)
        .items_start()
        .child(mark);
    if p.large_text() {
        // Give the single-line name the width of an unused check column.
        let check = check.map(|mark| trail(Some(mark)));
        return col()
            .w_full()
            .gap(p.space.s0_5)
            .child(line.child(title.grow(1.0).min_w(0.0)).children(check))
            .children(detail);
    }
    line.child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(p.space.s0_5)
            .child(title)
            .children(detail),
    )
    .child(trail(check))
}

/// Give task names a second line, as the pane picker does. Accessibility
/// sizes keep one line so a whole target can still be revealed above the
/// keyboard; the row's accessible name always retains the full identity.
fn resource_title(name: String, current: bool, p: &Look) -> El {
    let font = if current {
        p.phone.body.semibold()
    } else {
        p.phone.body
    };
    let title = text(name)
        .font(font)
        .color(p.roles.text.text.paint())
        .a11y_hidden();
    if p.large_text() {
        title.truncate()
    } else {
        title.wrap_anywhere().max_lines(2)
    }
}

/// The row that says where you are reports its layout, so Sessions can
/// open on it when it is out of sight. Scrolling runs no view for it.
pub(super) fn where_you_are(row: El) -> El {
    row.on_layout_tx(|d: &mut Desk, rect, tx| d.reveal_phone_current(rect, tx))
}

/// Session membership is already the group heading. Spend the second line on
/// what the pane is doing, as every list says it, or the shell's folder,
/// not repeated breadcrumbs.
fn resource_detail(
    desk: &Desk,
    resource: &Addressable,
    mark: Mark,
    name: &str,
    fallback: String,
    p: &Look,
) -> String {
    let agent = if resource.agent.is_some() {
        Some(fallback.as_str())
    } else {
        desk.activities.agent_name(&resource.id)
    };
    let words = crate::ui::sidebar::doing(agent, mark, p).map_or(fallback, |(words, _)| words);
    if resource.kind.is_terminal() && words == name {
        return String::new();
    }
    words
}

/// A session's panes that share a name are told apart in the list: the
/// second "bash" reads "bash 2". Only the list's words; the header and the
/// server keep the pane's own name.
pub(super) fn told_apart(
    desk: &Desk,
    all: std::rc::Rc<[Addressable]>,
) -> std::rc::Rc<[Addressable]> {
    let mut seen = std::collections::HashMap::<(u32, &str, String), usize>::new();
    let names: Vec<_> = (all.iter())
        .map(|resource| {
            let name = resource.presentation(desk).name;
            let count = seen.entry((resource.session_id, &resource.session, name.clone()));
            let count = count.or_default();
            *count += 1;
            (*count > 1).then(|| format!("{name} {count}"))
        })
        .collect();
    if names.iter().all(Option::is_none) {
        return all;
    }
    let mut all = all.to_vec();
    for (resource, name) in all.iter_mut().zip(names) {
        if let Some(name) = name {
            resource.shown_as(name);
        }
    }
    all.into()
}
