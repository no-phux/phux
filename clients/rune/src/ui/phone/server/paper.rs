//! A text on the phone's page: Markdown as Rune's own component sets it, in
//! phux's letters and colors. Nothing in it is fetched. What acts in it is what its
//! creator wrote out itself, which `server/paper/read.rs` finds.

use std::sync::Arc;

use phux_config::open_url::WebLink;
use rune::{Color, El, InlineAlign, InlineBox, Tx, col, el, row, text};
use rune_kit::markdown::Highlight;
use rune_kit::{InlineBoxItem, InlineDecorations, Markdown, MarkdownStyle, MissingImage};

use super::super::{surface, touchable};
use super::Look;
use crate::desk::Desk;
use crate::server::paper::Paper;
use crate::server::paper::goal::Tone;
use crate::server::paper::read::Part;
use crate::server::paper::read::{self, Page};
use crate::server::paper::table::{Table, Written};
use crate::ui::Rule;
use crate::ui::tokens::{Paint, Tokens, Voice};

mod list;

/// The text, which scrolls. One that `follows` begins at its end, and stays
/// there while more comes unless the person went up.
pub(super) fn view(key: String, paper: &Paper, follows: bool, room: f32, p: &Look) -> El {
    let s = &p.space;
    let room = room - 2.0 * s.s4;
    let body = match paper {
        Paper::Markdown(page) => document(page, room, p),
        Paper::Plain(words) => text(words.clone())
            .font(p.phone.mono)
            .color(p.roles.text.text.paint())
            .wrap_anywhere()
            .selectable(true)
            .w_full(),
    };
    col()
        .key(key)
        .role(if follows { "log" } else { "document" })
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: follows,
        })
        .px(s.s4)
        .py(s.s3)
        .child(body)
}

fn document(page: &Arc<Page>, room: f32, p: &Look) -> El {
    let parts = page.parts.iter().enumerate();
    let parts = parts.map(|(at, part)| match part {
        Part::Table(table) if !list::fits(table, page, room, p) => list::view(page, at, room, p),
        Part::Quiet(words) => {
            let words = markdown(words, page, room, style(p), p).build(&p.kit);
            let line = col().grow(1.0).child(Rule::Muted.line(p));
            let row = row().key(format!("part-{at}")).w_full().items_center();
            row.gap(p.space.s2)
                .child(col().min_w(0.0).child(words))
                .child(line)
        }
        Part::Text(text) | Part::Table(Table { whole: text, .. }) => {
            let part = markdown(text, page, room, style(p), p);
            part.key(format!("part-{at}")).build(&p.kit)
        }
    });
    col().w_full().gap(p.space.s4).children(parts)
}

/// Strangers may have written some of it: a picture is its words, HTML is
/// shown as it is written, and only a link to the web is one.
/// What is too wide goes on in the next line: a finger that moves sideways
/// turns to the page beside.
fn markdown(
    text: &Written,
    page: &Arc<Page>,
    room: f32,
    style: MarkdownStyle,
    p: &Look,
) -> Markdown {
    let tones = text.tones.iter().map(|(at, tone)| {
        let word = Highlight::new().bg(Color::TRANSPARENT);
        (at.clone(), word.fg(color(*tone, p)))
    });
    let written = Markdown::new(&text.source)
        .style(style)
        .highlights(tones)
        .html_as_text(true)
        .missing_image(MissingImage::AltText)
        .tasks_read_only()
        .wrap_anywhere(true)
        .windowed(true)
        .selectable(true)
        .link_menu(false)
        .link_targets(|url| read::way(url).is_some() || WebLink::parse(url).is_ok())
        .on_link(Desk::follows_link);
    if page.buttons.is_empty() {
        return written;
    }
    // The colors are in the style, which the component compares itself.
    let look = (p.type_scale.to_bits(), p.increased_contrast, p.forced);
    let written = written.on_inline_text_key((&page.buttons, room.to_bits(), look));
    let (page, p) = (Arc::clone(page), p.clone());
    written.on_inline_text(move |_, words| {
        let mut out = InlineDecorations::new();
        for at in Page::struts_in(words) {
            let place = InlineBox::new(0.0, p.space.touch_min).align(InlineAlign::TextCenter);
            let item = InlineBoxItem::replace(at, place, el());
            out.push_inline_box(item.a11y_exclude_replaced(true).copy_replaced(false));
        }
        for (at, number) in Page::buttons_in(words) {
            if let Some(button) = page.buttons.get(number) {
                let ([width, height], button) = act(button, room, &p);
                let place = InlineBox::new(width, height).align(InlineAlign::TextCenter);
                let item = InlineBoxItem::replace(at, place, button);
                out.push_inline_box(item.a11y_exclude_replaced(true).copy_replaced(false));
            }
        }
        out
    })
}

/// A button, and the room that it has: a finger's, around a face that is no
/// taller than its words need. Where they are too long they go on below.
fn act(button: &read::Button, room: f32, t: &Tokens) -> ([f32; 2], El) {
    let (font, least) = (t.phone.label.medium(), t.space.touch_min);
    let most = room - 2.0 * t.space.s4;
    let label = rune::text::measure(&button.label, &[], font, Some(most.max(least)));
    let face = label.1.ceil() + 2.0 * t.space.s2;
    let width = (label.0.ceil() + 2.0 * t.space.s4).clamp(least, room.max(least));
    let height = face.max(least);
    let words = text(button.label.clone())
        .font(font)
        .color(t.roles.text.text.paint())
        .wrap()
        .align(rune::Align::Center)
        .a11y_hidden();
    let face = row().w_full().h(face).center().px(t.space.s3);
    let face = surface(face.radius(t.radius.full), t).child(words);
    let (key, pressed) = (button.key.clone(), button.clone());
    let target = col()
        .key(format!("phone-two-do-{key}"))
        .size(width, height)
        .radius(t.radius.full)
        .center()
        .role("button")
        .label(button.label.clone())
        .focusable(true)
        .child(face);
    let target = touchable(target, t)
        .on_layout_tx(move |desk: &mut Desk, _, tx: &mut Tx| {
            desk.button_lies(&key, tx.clock());
            tx.live_only();
        })
        .on_press(move |desk: &mut Desk, tx: &mut Tx| desk.press_in_paper(&pressed, tx.clock()));
    ([width, height], target)
}

fn color(tone: Tone, t: &Tokens) -> Color {
    use phux_design::Tone as Role;
    let role = match tone {
        Tone::Good => Role::Done,
        Tone::Warn => Role::NeedsYou,
        Tone::Bad => Role::Failed,
        Tone::Busy => Role::Working,
        Tone::Quiet => return t.roles.text.dim.paint(),
    };
    t.status.tone(role).ink
}

fn style(t: &Tokens) -> MarkdownStyle {
    let ty = &t.phone;
    let style = MarkdownStyle::from_kit(&t.kit)
        .table_full_width(true)
        .body_font(ty.body)
        .code_block_font(ty.mono)
        .heading_font(1, ty.title.semibold())
        .heading_font(2, ty.lead.semibold());
    let style = (3..=5).fold(style, |style, level| {
        style.heading_font(level, ty.body.semibold())
    });
    style
        .heading_font(6, ty.caption)
        .heading_level_color(6, t.roles.text.dim.paint())
}
