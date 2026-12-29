//! The bars around a block over protocol 2: back to the sessions, where the
//! person is, the Inbox, and the tabs and blocks beside this one.

use phux_client::blocks::State as Link;
use phux_client_core::blocks::{Own, Row, SessionView, card, rows, title};
use phux_core::SessionKey;
use phux_core::block::{Block, BlockKey, TabKey};
use phux_design::State;
use rune::{El, col, el, row, text};

use super::super::{Look, floating_round, icons, surface, touchable};
use super::mark_of;
use crate::activity::Mark;
use crate::desk::Desk;
use crate::desk::phone::server::blocks_here;
use crate::ui::state_marks::{face, loudest, tells};
use crate::ui::tokens::layout::PHONE;
use crate::ui::tokens::{Paint, Voice};

/// Back, the place, find while there is a picture, and the Inbox with a dot
/// while something waits.
pub(in crate::ui::phone) fn top_bar(desk: &Desk, p: &Look) -> Option<El> {
    let server = desk.server()?;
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
    let waiting = server.needs_you();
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
                d.phone.top_bar_h = r[3];
            })
            .w_full()
            .px(s.s3)
            .pb(s.s1)
            .gap(s.s1)
            .items_start()
            .window_drag()
            .child(back)
            .child(place(desk, p))
            .children(chat(desk, p))
            .children(find(desk, p))
            .child(inbox),
    )
}

/// Between what an agent shows and what it said, where its hooks tell that.
fn chat(desk: &Desk, p: &Look) -> Option<El> {
    let server = desk.server()?;
    server.chat()?;
    let toggle = |d: &mut Desk| {
        if let Some(on) = d.phone.server_mut() {
            on.server.toggle_chat();
        }
    };
    Some(crate::ui::conversation::switch(
        server.reads_chat(),
        toggle,
        p,
    ))
}

/// Looks for words in what the block showed. A second tap has it away.
fn find(desk: &Desk, p: &Look) -> Option<El> {
    let server = desk.server()?;
    server.pane.as_ref()?.seen()?;
    if server.reads_chat() {
        return None;
    }
    let look = floating_round(
        desk,
        "phone-find-open",
        "Find",
        &icons::SEARCH,
        "magnifyingglass",
        None,
        p,
    );
    Some(look.on_press(|d: &mut Desk, tx: &mut rune::Tx| {
        if d.is_finding() {
            d.close_find();
            tx.blur();
        } else {
            d.open_find();
        }
    }))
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
    let label = if detail.is_empty() {
        format!("{title}. Switch session")
    } else {
        format!("{title}, {detail}. Switch session")
    };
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
        .on_press(Desk::open_phone_switcher)
        .child(lines);
    touchable(place, p)
}

fn words(desk: &Desk) -> (String, String) {
    let Some(server) = desk.server() else {
        return Default::default();
    };
    let name = server.name.clone();
    let away = match server.computer.state() {
        Link::Looking { .. } => Some(format!("{} {name}…", server.looking())),
        Link::Refused(_) => Some(format!("Not let in · {name}")),
        Link::Here(_) | Link::Old => None,
    };
    let session = server.look(|view, _| view.session().name.clone());
    match (server.title().zip(session), away) {
        (Some((title, _)), Some(away)) => (title, away),
        (Some((title, session)), None) => (title, format!("{session} · {name}")),
        // The stage says how far it is.
        (None, _) => (name, String::new()),
    }
}

/// One chip of a strip.
struct Chip {
    key: String,
    label: String,
    mark: Mark,
    active: bool,
}

/// The tabs of the session. The one on screen has its blocks in its own chip
/// when it holds several. They step aside while the person types.
pub(in crate::ui::phone) fn tabs(desk: &Desk, p: &Look) -> Option<El> {
    let server = desk.server()?;
    let is_typing = desk.phone_typing() && !desk.hardware_keys_only();
    if is_typing || desk.phone_page().is_some() {
        return None;
    }
    let session = server.session()?;
    let (tabs, blocks) = server.look(|view, own| (tab_chips(view, own), block_chips(view, own)))?;
    if tabs.len() < 2 && blocks.len() < 2 {
        return None;
    }
    let mut blocks = Some(blocks).filter(|blocks| blocks.len() > 1);
    let chips = tabs
        .into_iter()
        .map(|(tab, chip)| match blocks.take_if(|_| chip.active) {
            Some(blocks) => group(chip, session, blocks, p),
            None => pill(chip, p, move |d: &mut Desk| d.go_to_tab_on_server(tab)),
        });
    let chips: Vec<_> = chips.collect();
    let s = &p.space;
    let strip = row()
        .key("phone-tabs")
        .w_full()
        .min_w(0.0)
        .gap(s.s1)
        .items_center()
        .scroll_x()
        .scroll_edge_fade(s.s5)
        .scroll_margin(s.s5)
        .children(chips);
    Some(row().w_full().px(s.s3).child(strip))
}

/// The tab on screen with its blocks inside it: one frame around them.
fn group(tab: Chip, session: SessionKey, blocks: Vec<(BlockKey, Chip)>, p: &Look) -> El {
    let blocks = blocks.into_iter().map(|(block, chip)| {
        pill(chip, p, move |d: &mut Desk| {
            d.open_block_of_server(session, block);
        })
    });
    row()
        .key(tab.key)
        .role("group")
        .label(format!("Tab {}", tab.label))
        .items_center()
        .radius(p.radius.full)
        .border(p.space.hairline, p.roles.border.control.paint())
        .children(blocks)
}

fn marked(view: &SessionView, row: &Row) -> Mark {
    let state = card(view, row.block).state;
    mark_of(&state, row.needs_you, row.finished_unseen)
}

fn tab_chips(view: &SessionView, own: &Own) -> Vec<(TabKey, Chip)> {
    let rows = rows(view);
    let shown = own.focused(view).and_then(|block| view.tab_of(block));
    let chip = |tab: TabKey| {
        let marks = rows.iter().filter(|row| row.tab == Some(tab));
        let marks = marks.filter(|row| view.block(row.block).is_none_or(Block::is_counted));
        Chip {
            key: format!("phone-two-tab-{tab}"),
            label: own.tab_title(view, tab),
            mark: loudest(marks.map(|row| marked(view, row))).unwrap_or(Mark::None),
            active: shown == Some(tab),
        }
    };
    view.tabs().map(|tab| (tab.key, chip(tab.key))).collect()
}

fn block_chips(view: &SessionView, own: &Own) -> Vec<(BlockKey, Chip)> {
    let chip = |(row, active): (Row, bool)| {
        let chip = Chip {
            key: format!("phone-two-block-{}", row.block),
            label: title(view, row.block),
            mark: marked(view, &row),
            active,
        };
        (row.block, chip)
    };
    blocks_here(view, own).into_iter().map(chip).collect()
}

fn pill(chip: Chip, p: &Look, press: impl Fn(&mut Desk) + 'static) -> El {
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
    let reveal = active.then(|| super::super::bars::reveal_selection("phone-tabs", key.clone()));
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
