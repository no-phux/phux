//! The phone's About, in Settings.

use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::settings::{primary, secondary};
use super::tokens::{Paint, Tokens};
use super::{Level, Size, button, heading};
use crate::VERSION;
use crate::desk::Desk;

/// What a person reports: the distributed app's own name and version, when
/// it has one, and the app core inside it.
fn version(desk: &Desk) -> String {
    let app = desk
        .native
        .as_ref()
        .and_then(|native| native.app.as_deref());
    app.map_or_else(
        || format!("Phux app {VERSION}"),
        |app| format!("{app} (app core {VERSION})"),
    )
}

/// What a person reports from the phone: the app, the device and its
/// system, and the computer with its phux. Copy version info copies them.
pub(crate) fn version_lines(desk: &Desk) -> Vec<String> {
    let native = desk.native.as_ref();
    let device = native.and_then(|n| n.device.clone());
    let server = (native.and_then(|n| n.server.as_ref()))
        .map(|(host, version)| format!("{host} · phux {version}"));
    [Some(version(desk)), device, server]
        .into_iter()
        .flatten()
        .collect()
}

/// The phone's About: its versions, a way to copy them, and What's new.
pub(super) fn about(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let lines = version_lines(desk);
    let copied = lines.join("\n");
    let words = lines.into_iter().enumerate().map(|(index, line)| {
        let (font, ink) = if index == 0 {
            (primary(t), t.roles.text.text.paint())
        } else {
            (secondary(t), t.roles.text.dim.paint())
        };
        text(line).font(font).color(ink).wrap()
    });
    let size = Size::LARGE.touch(true);
    let copy = button(
        "about-copy",
        "Copy version info",
        ButtonVariant::Outline,
        size,
        t,
    )
    .on_press(move |_: &mut Desk, tx: &mut rune::Tx| tx.copy(copied.clone()));
    let news = button("about-news", "What's new", ButtonVariant::Outline, size, t)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.phone_news(tx));
    col()
        .w_full()
        .gap(s.s2)
        .child(heading(Level::Group, "About", t.touch(), t))
        .children(words)
        .child(
            text("Updates come through TestFlight or the App Store.")
                .font(secondary(t))
                .color(t.roles.text.dim.paint())
                .wrap(),
        )
        .child(row().w_full().gap(s.s2).flex_wrap().child(copy).child(news))
}
