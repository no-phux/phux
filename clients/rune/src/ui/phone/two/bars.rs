//! The bars around a block over protocol 2: back to the sessions, where the
//! person is, the Inbox, and the tabs and blocks beside this one.

use phux_client::blocks::State as Link;
use phux_client_core::blocks::{Own, SessionView, card, rows, title};
use phux_core::block::{BlockKey, TabKey};
use phux_design::State;
use rune::{El, col, el, row, text};

use super::super::{Look, floating_round, icons, surface, touchable};
use super::mark_of;
use crate::activity::Mark;
use crate::desk::Desk;
use crate::ui::state_marks::{face, loudest, tells};
use crate::ui::tokens::layout::PHONE;
use crate::ui::tokens::{Paint, Voice};

/// Back, the place, and the Inbox with a dot while something waits.
pub(in crate::ui::phone) fn top_bar(desk: &Desk, p: &Look) -> Option<El> {
    let two = desk.two()?;
    let s = &p.space;
    let back = floating_round(
        desk,
        "phone-back",
        "Sessions",
        &icons::CHEVRON_LEFT,
        "chevron.left",
        None,
        p,
    )
    .on_press(Desk::open_phone_sessions);
    let waiting = two.needs_you();
    let name = match waiting {
        0 => "Inbox".to_owned(),
        n => format!(
            "Inbox, {}",
            phux_design::plural("count.needs_you", n).unwrap_or_default()
        ),
    };
    let dot = (waiting > 0).then(|| p.status.state(State::NeedsYou).tone.ink);
    let inbox = floating_round(desk, "phone-inbox", &name, &icons::INBOX, "tray", dot, p)
        .on_press(Desk::toggle_inbox);
    Some(
        row()
            .key("phone-top")
            .on_layout(|d: &mut Desk, r| {
                if let Some(phone) = d.phone.as_mut() {
                    phone.top_bar_h = r[3];
                }
            })
            .w_full()
            .px(s.s3)
            .pb(s.s1)
            .gap(s.s1)
            .items_start()
            .window_drag()
            .child(back)
            .child(place(desk, p))
            .child(inbox),
    )
}

/// What is on screen, over its session and the computer.
fn place(desk: &Desk, p: &Look) -> El {
    let (title, detail) = words(desk);
    let line = |words: String, font, ink: phux_design::Rgba8| {
        text(words)
            .min_w(0.0)
            .shrink()
            .font(font)
            .color(ink.paint())
            .truncate()
    };
    let label = format!("{title}, {detail}. Sessions");
    let lines = col()
        .min_w(0.0)
        .shrink()
        .child(line(title, p.phone.lead.semibold(), p.roles.text.text))
        .child(line(detail, p.phone.caption, p.roles.text.dim));
    let place = row()
        .key("phone-place")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .min_h(p.round())
        .px(p.space.s2)
        .radius(p.radius.md)
        .items_center()
        .label(label)
        .on_press(Desk::open_phone_sessions)
        .child(lines);
    touchable(place, p)
}

fn words(desk: &Desk) -> (String, String) {
    let Some(two) = desk.two() else {
        return Default::default();
    };
    let name = two.name.clone();
    let away = match two.computer.state() {
        Link::Looking { .. } => Some("Looking for it…"),
        Link::Refused(_) => Some("Not let in"),
        Link::Here(_) | Link::Old => None,
    };
    let here = two.look(|view, own| {
        let block = own.focused(view)?;
        Some((title(view, block), view.session().name.clone()))
    });
    match (here.flatten(), away) {
        (Some((title, _)), Some(away)) => (title, format!("{away} · {name}")),
        (Some((title, session)), None) => (title, format!("{session} · {name}")),
        (None, away) => (name, away.unwrap_or_default().to_owned()),
    }
}

/// One chip of a strip.
struct Chip {
    key: String,
    label: String,
    mark: Mark,
    active: bool,
}

/// The tabs of the session, and over them what else is in this tab. They
/// step aside while the person types.
pub(in crate::ui::phone) fn tabs(desk: &Desk, p: &Look) -> Option<El> {
    let two = desk.two()?;
    if desk.phone_typing() && !desk.hardware_keys_only() {
        return None;
    }
    let (tabs, blocks) = two.look(|view, own| (tab_chips(view, own), block_chips(view, own)))?;
    let tabs = (tabs.len() > 1).then(|| {
        let chips = tabs.into_iter().map(|(tab, chip)| {
            pill(chip, "phone-tabs", p, move |d: &mut Desk| {
                let turn = d.two.as_mut().map(|on| on.two.show_tab(tab));
                d.took_turn(turn.unwrap_or_default());
            })
        });
        strip("phone-tabs", chips.collect(), p)
    });
    let session = two.session()?;
    let blocks = (blocks.len() > 1).then(|| {
        let chips = blocks.into_iter().map(|(block, chip)| {
            pill(chip, "phone-panes", p, move |d: &mut Desk| {
                d.open_block_of_two(session, block);
            })
        });
        strip("phone-panes", chips.collect(), p)
    });
    (tabs.is_some() || blocks.is_some()).then(|| col().w_full().children(blocks).children(tabs))
}

fn marked(view: &SessionView, row: &phux_client_core::blocks::Row) -> Mark {
    let state = card(view, row.block).state;
    mark_of(&state, row.needs_you, row.finished_unseen)
}

fn tab_chips(view: &SessionView, own: &Own) -> Vec<(TabKey, Chip)> {
    let rows = rows(view);
    let shown = own.focused(view).and_then(|block| view.tab_of(block));
    let chip = |tab: TabKey| {
        let marks = rows.iter().filter(|row| row.tab == Some(tab));
        Chip {
            key: format!("phone-two-tab-{tab}"),
            label: own.tab_title(view, tab),
            mark: loudest(marks.map(|row| marked(view, row))).unwrap_or(Mark::None),
            active: shown == Some(tab),
        }
    };
    view.tabs().map(|tab| (tab.key, chip(tab.key))).collect()
}

/// What is in the tab on screen, or shown with it.
fn block_chips(view: &SessionView, own: &Own) -> Vec<(BlockKey, Chip)> {
    let shown = own.focused(view);
    let tab = shown.and_then(|block| view.tab_of(block));
    let here = |row: &phux_client_core::blocks::Row| {
        let of_tab = row.tab.or_else(|| view.tab_of(row.seen_in?));
        tab.is_some() && of_tab == tab
    };
    let chip = |row: &phux_client_core::blocks::Row| Chip {
        key: format!("phone-two-block-{}", row.block),
        label: title(view, row.block),
        mark: marked(view, row),
        active: shown == Some(row.block),
    };
    let rows = rows(view).into_iter().filter(here);
    rows.map(|row| (row.block, chip(&row))).collect()
}

fn strip(key: &'static str, chips: Vec<El>, p: &Look) -> El {
    let s = &p.space;
    row().w_full().px(s.s3).child(
        row()
            .key(key)
            .w_full()
            .min_w(0.0)
            .items_center()
            .scroll_x()
            .scroll_edge_fade(s.s5)
            .scroll_margin(s.s5)
            .children(chips),
    )
}

fn pill(chip: Chip, strip: &'static str, p: &Look, press: impl Fn(&mut Desk) + 'static) -> El {
    let s = &p.space;
    let Chip {
        key,
        label,
        mark,
        active,
    } = chip;
    let (ink, font) = if active {
        (p.roles.text.text, p.phone.label.semibold())
    } else {
        (p.roles.text.dim, p.phone.label.medium())
    };
    let told = tells(mark).then(|| face(mark, p));
    let face = row()
        .h(s.s8)
        .min_w(0.0)
        .max_w(PHONE.tab_max_w)
        .px(s.s3)
        .gap(s.icon_gap)
        .radius(p.radius.full)
        .items_center()
        .children(told.as_ref().map(|told| {
            rune::icon(told.icon, p.icon.size.sm)
                .color(told.ink)
                .a11y_hidden()
        }))
        .child(
            text(label.clone())
                .min_w(0.0)
                .shrink()
                .font(font)
                .color(ink.paint())
                .truncate(),
        );
    let face = if active { surface(face, p) } else { face };
    let reveal = active.then(|| super::super::bars::reveal_selection(strip, key.clone()));
    let pill = el()
        .key(key)
        .h(s.touch_min)
        .min_w(s.touch_min)
        .radius(p.radius.full)
        .center()
        .role("tab")
        .focus_selected(active)
        .label(label)
        .description(told.and_then(|told| told.word).unwrap_or_default())
        .on_press(press)
        .child(face)
        .children(reveal);
    touchable(pill, p)
}
