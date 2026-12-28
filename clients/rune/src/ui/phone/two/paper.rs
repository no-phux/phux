//! A text on the phone's page: Markdown as Rune's own component sets it, in
//! phux's letters and colors. Nothing in it is fetched. What acts in it is what its
//! creator wrote out itself, which `two/paper/read.rs` finds.

use std::sync::Arc;

use phux_config::open_url::WebLink;
use rune::{Color, El, InlineAlign, InlineBox, Tx, col, row, text};
use rune_kit::markdown::Highlight;
use rune_kit::{InlineBoxItem, InlineDecorations, Markdown, MarkdownStyle, MissingImage};

use super::super::{surface, touchable};
use super::Look;
use crate::desk::Desk;
use crate::two::paper::Paper;
use crate::two::paper::goal::Tone;
use crate::two::paper::read::{self, Page};
use crate::ui::tokens::{Paint, Tokens, Voice};

/// The text, which scrolls. One that `follows` begins at its end, and stays
/// there while more comes unless the person went up.
pub(super) fn view(key: String, paper: &Paper, follows: bool, room: f32, p: &Look) -> El {
    let s = &p.space;
    let body = match paper {
        Paper::Markdown(page) => markdown(page, room, p).build(&p.kit),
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

/// Strangers may have written some of it: a picture is its words, HTML is
/// shown as it is written, and only a link to the web is one.
fn markdown(page: &Arc<Page>, room: f32, p: &Look) -> Markdown {
    let tones = page.tones.iter().map(|(at, tone)| {
        let word = Highlight::new().bg(Color::TRANSPARENT);
        (at.clone(), word.fg(color(*tone, p)))
    });
    let written = Markdown::new(&page.source)
        .style(style(p))
        .highlights(tones)
        .html_as_text(true)
        .missing_image(MissingImage::AltText)
        .tasks_read_only()
        .scroll_wide(true)
        .wrap_anywhere(true)
        .windowed(true)
        .selectable(true)
        .link_menu(false)
        .link_targets(|url| read::way(url).is_some() || WebLink::parse(url).is_ok())
        .on_link(Desk::follows_link);
    if page.buttons.is_empty() {
        return written;
    }
    let (page, p) = (Arc::clone(page), p.clone());
    written.on_inline_text(move |_, words| {
        let mut out = InlineDecorations::new();
        for (at, number) in Page::buttons_in(words) {
            if let Some(button) = page.buttons.get(number) {
                let (place, button) = act(button, room, &p);
                let item = InlineBoxItem::replace(at, place, button);
                out.push_inline_box(item.a11y_exclude_replaced(true).copy_replaced(false));
            }
        }
        out
    })
}

/// A button in a line, and the room that it has there: a finger's, around a
/// face that is no taller than its words need.
fn act(button: &read::Button, room: f32, t: &Tokens) -> (InlineBox, El) {
    let (font, least) = (t.phone.label.medium(), t.space.touch_min);
    let label = rune::text::measure(&button.label, &[], font, None);
    let face = label.1.ceil() + 2.0 * t.space.s2;
    let width = (label.0.ceil() + 2.0 * t.space.s4).clamp(least, room.max(least));
    let height = face.max(least);
    let words = text(button.label.clone())
        .font(font)
        .color(t.roles.text.text.paint())
        .truncate()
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
    let place = InlineBox::new(width, height).align(InlineAlign::TextCenter);
    (place, target)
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
        .body_font(ty.body)
        .code_block_font(ty.mono)
        .heading_font(1, ty.title.semibold())
        .heading_font(2, ty.lead.semibold());
    (3..=6).fold(style, |style, level| {
        style.heading_font(level, ty.body.semibold())
    })
}
