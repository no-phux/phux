//! A text on the phone's page: Markdown as Rune's own component sets it, in
//! phux's letters and colors. Nothing in it is fetched or run.

use phux_config::open_url::WebLink;
use rune::{El, col, text};
use rune_kit::{Markdown, MarkdownStyle, MissingImage};

use super::Look;
use crate::desk::Desk;
use crate::two::paper::Paper;
use crate::ui::tokens::{Paint, Tokens, Voice};

/// The text, which scrolls. One that `follows` begins at its end, and stays
/// there while more comes unless the person went up.
pub(super) fn view(key: String, paper: &Paper, follows: bool, p: &Look) -> El {
    let s = &p.space;
    let body = match paper {
        Paper::Markdown(source) => markdown(source).style(style(p)).build(&p.kit),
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
fn markdown(source: &str) -> Markdown {
    Markdown::new(source)
        .html_as_text(true)
        .missing_image(MissingImage::AltText)
        .tasks_read_only()
        .scroll_wide(true)
        .wrap_anywhere(true)
        .windowed(true)
        .selectable(true)
        .link_menu(false)
        .link_targets(|url| WebLink::parse(url).is_ok())
        .on_link(Desk::asks_to_visit)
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
