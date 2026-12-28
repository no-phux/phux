//! A table that is wider than the page, as a list: each row with its title,
//! the rest of it in a quiet line, and its buttons where a finger reaches
//! them.

use std::sync::Arc;

use phux_config::open_url::WebLink;
use rune::{El, Tx, col, el, row};

use super::{act, markdown, style};
use crate::desk::Desk;
use crate::server::paper::read::{Page, Part, way};
use crate::server::paper::table::{Column, Item, Table};
use crate::ui::Rule;
use crate::ui::phone::Look;
use crate::ui::tokens::{Paint, Voice};

/// Whether each column has the room that it needs.
pub(super) fn fits(table: &Table, page: &Page, room: f32, p: &Look) -> bool {
    let columns = table.columns.iter();
    let needs: f32 = columns.map(|column| width(column, page, room, p)).sum();
    table.items.is_empty() || needs <= room
}

fn width(column: &Column, page: &Page, room: f32, p: &Look) -> f32 {
    let font = p.phone.body;
    let wide = |words: &str, font| rune::text::measure(words.trim(), &[], font, None).0;
    let buttons = column.buttons.iter().map(|at| &page.buttons[*at]);
    let buttons: f32 = buttons
        .map(|button| act(button, room, p).0[0] + p.space.s2)
        .sum();
    let words = wide(&column.words, font) + buttons;
    // More than the component leaves at each side. It takes the width of the
    // marks for that of the buttons, which may be a point too little.
    words.max(wide(&column.head, font.semibold())).ceil() + 2.0 * p.space.s4
}

/// The part `at` of `page`, which is a table.
pub(super) fn view(page: &Arc<Page>, at: usize, room: f32, p: &Look) -> El {
    let Part::Table(table) = &page.parts[at] else {
        return el();
    };
    let count = table.items.len();
    let (page, look) = (Arc::clone(page), p.clone());
    // About a title, a line and buttons.
    let height = p.phone.body.size * 3.0 + p.space.touch_min;
    col()
        .key(format!("part-{at}"))
        .role("list")
        .w_full()
        .transition(rune::Transition::none())
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            height,
            |_: &Desk, nth| format!("row-{nth}").into(),
            move |_, nth| {
                let Part::Table(table) = &page.parts[at] else {
                    return el();
                };
                let row = item(&table.items[nth], &page, room, &look);
                // VoiceOver calls the actions of nothing that has no key.
                let row = row.key(format!("phone-two-item-{at}-{nth}"));
                let is_first = nth == 0;
                let rule = (!is_first).then(|| Rule::Muted.line(&look));
                col().w_full().children(rule).child(row)
            },
        )
}

fn item(item: &Item, page: &Arc<Page>, room: f32, p: &Look) -> El {
    let (s, ty) = (&p.space, &p.phone);
    let title = style(p).body_font(ty.body.semibold());
    let line = style(p).body_font(ty.label).text(p.roles.text.dim.paint());
    let words = [(&item.title, title), (&item.line, line)];
    let words = words
        .into_iter()
        .filter(|(words, _)| !words.source.is_empty());
    let words = words.map(|(words, style)| markdown(words, page, room, style, p).build(&p.kit));
    let buttons = item.buttons.iter().map(|at| &page.buttons[*at]);
    let targets = buttons.clone().map(|button| act(button, room, p).1);
    let targets = (!item.buttons.is_empty()).then(|| {
        let line = row().w_full().flex_wrap().gap(s.s2).children(targets);
        line.a11y_hidden()
    });
    let read = col().w_full().gap(s.s1).children(words).a11y_hidden();
    // It is one thing to somebody who hears it.
    let whole = col()
        .w_full()
        .py(s.s3)
        .gap(s.s1)
        .role("listitem")
        .label(item.spoken.clone())
        .child(read)
        .children(targets);
    let whole = buttons.fold(whole, |whole, button| {
        let pressed = button.clone();
        let press = move |desk: &mut Desk, tx: &mut Tx| desk.press_in_paper(&pressed, tx.clock());
        whole.a11y_action(button.key.clone(), button.label.clone(), press)
    });
    let leads = |to: &str| way(to).is_some() || WebLink::parse(to).is_ok();
    let links = item.links.iter().filter(|(_, to)| leads(to));
    links.fold(whole, |whole, (label, to)| {
        let goal = to.clone();
        let follow = move |desk: &mut Desk, _: &mut Tx| desk.follows_link(&goal);
        whole.a11y_action(to.clone(), label.clone(), follow)
    })
}
