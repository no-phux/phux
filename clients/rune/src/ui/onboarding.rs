//! First-run onboarding, drawn where the terminals go: the sidebar and title
//! bar stay, so every pick on the Look step shows on the real window. While
//! an agent brings a setup over, its pane sits beside the step.
//!
//! Actions are kit buttons (`Submit` for the step's one primary action),
//! choices kit checkboxes, status the OWN `tone_badge`.

use phux_design::State;
use rune::{Align, Color, Cx, DragItem, El, TextStyle, col, el, row, text};
use rune_kit::ButtonVariant;

use super::badge::tone_badge;
use super::tokens::{Paint, Tier, Tokens, Voice};
use super::{Level, Size, button, heading as level_heading, icons, panes};
use crate::desk::Desk;
use crate::desk::onboarding::{Migrate, Probe};
use crate::keys::{self, Shortcut};
use crate::onboarding::{self as words, Grant, PERMISSIONS, Service, Step};
use crate::theme::{self, Theme};

mod agents;
mod done;
// style-literals: illustration. The Look step's little windows are art.
#[allow(clippy::disallowed_methods)]
mod look;
mod machines;
mod migrate;
#[cfg(test)]
mod tests;

/// Onboarding's geometry: column widths and art sizes the token schema has
/// no role for. Component sizes, not style.
struct Geometry {
    /// The widest a step's heading and lead run.
    heading_max: f32,
    welcome_max: f32,
    /// A panel of choices, and the narrower single-column ones.
    panel_max: f32,
    list_max: f32,
    machines_max: f32,
    status_max: f32,
    /// One of the Agents step's cards.
    card_w: f32,
    card_min_h: f32,
    /// The heading's icon tile, and a card's.
    hero_tile: f32,
    card_tile: f32,
    /// The brand fox on Welcome and Done, and the app badge to drag.
    fox: f32,
    fox_done: f32,
    badge: f32,
    /// A Bring-your-setup agent tile.
    agent_tile_w: f32,
    agent_tile_h: f32,
}

const GEOMETRY: Geometry = Geometry {
    heading_max: 560.0,
    welcome_max: 520.0,
    panel_max: 600.0,
    list_max: 400.0,
    machines_max: 460.0,
    status_max: 420.0,
    card_w: 236.0,
    card_min_h: 220.0,
    hero_tile: 48.0,
    card_tile: 44.0,
    fox: 96.0,
    fox_done: 80.0,
    badge: 44.0,
    agent_tile_w: 84.0,
    agent_tile_h: 68.0,
};

/// The terminal area: the step when onboarding is open, the panes otherwise,
/// and both while the migration's agent works.
pub(super) fn stage(desk: &Desk, p: &Tokens, cx: &Cx<Desk>) -> El {
    // The grant sheet moves the window in device pixels.
    desk.scale.set(cx.env().scale);
    if !desk.onboarding.open || desk.bare.is_some() {
        return panes::view(desk, p, cx);
    }
    let t = p;
    desk.onboarding.fox.still.set(p.motion.reduced);
    let ground = t.roles.layer.ground.paint();
    let step = panes::card(
        el().w_full().h_full().fill(ground).child(page(desk, t)),
        ground,
        panes::Lit::Resting,
        p,
    );
    if !desk.onboarding.migrating() {
        return el()
            .key("onboarding")
            .grow(1.0)
            .w_full()
            .min_h(0.0)
            .child(step);
    }
    row()
        .key("onboarding")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .gap(t.space.card_gap)
        .child(el().w(0.0).grow(0.8).min_w(0.0).h_full().child(step))
        .child(
            col()
                .w(0.0)
                .grow(1.2)
                .min_w(0.0)
                .h_full()
                .child(panes::view(desk, p, cx)),
        )
}

/// One step, centred while it fits and scrolling when it doesn't.
fn page(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let step = desk.onboarding.step;
    let body = match step {
        Step::Welcome => welcome(desk, t),
        Step::Look => look::look(desk, t),
        Step::Agents => agents::agents(desk, t),
        Step::Migrate => migrate::migrate(desk, t),
        Step::Machines => machines::machines(desk, t),
        Step::Done => done::done(desk, t),
    };
    let content = col()
        .key(format!("onboarding-{}", step.id()))
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .w_full()
                .px(s.s6)
                .py(s.s5)
                .gap(s.s4)
                .items_center()
                .transition(super::motion::fade(t))
                .child(body),
        );
    let page = col().w_full().h_full().role("dialog").label("Set up phux");
    let page = if step == Step::Welcome {
        page.description(words::PROMISE.welcome)
    } else {
        page
    };
    // Back and Continue stay under the step, in sight however it scrolls.
    let nav = nav(desk, t).map(|nav| col().w_full().pb(s.s5).items_center().child(nav));
    page.child(el().grow(1.0))
        .child(content)
        .children(nav)
        .child(el().grow(1.0))
        .children(
            desk.onboarding
                .grant_sheet
                .then(|| agents::grant_sheet(desk, t)),
        )
}

fn heading(glyph: &'static rune::Icon, title: &'static str, lead: &'static str, t: &Tokens) -> El {
    col()
        .w_full()
        .max_w(GEOMETRY.heading_max)
        .gap(t.space.s2)
        .items_center()
        .child(tile(glyph, GEOMETRY.hero_tile, t))
        .child(
            text(title)
                .font(t.ty.display.medium())
                .color(t.roles.text.text.paint())
                .align(Align::Center)
                .role("heading")
                .level(1)
                .wrap(),
        )
        .child(
            text(lead)
                .font(t.ty.body)
                .color(t.roles.text.dim.paint())
                .align(Align::Center)
                .wrap(),
        )
}

/// An icon on a neutral tile: colour means state, never decoration (D8).
fn tile(glyph: &'static rune::Icon, size: f32, t: &Tokens) -> El {
    let radius = if size > GEOMETRY.card_tile {
        t.radius.lg
    } else {
        t.radius.md
    };
    el().size(size, size)
        .radius(radius)
        .continuous_corners()
        .fill(t.roles.wash.current.paint())
        .center()
        .child(rune::icon(glyph, size / 2.0).color(t.roles.text.text.paint()))
        .a11y_hidden()
}

/// A secondary action (kit `Outline`).
fn quiet(key: impl Into<String>, label: impl Into<String>, t: &Tokens) -> El {
    button(key, label, ButtonVariant::Outline, Size::LARGE, t)
}

/// A neutral word on a hairline: Recommended. Not a status, so no tone.
fn badge(words: impl Into<String>, t: &Tokens) -> El {
    el().px(t.space.s2)
        .py(t.space.s0_5)
        .radius(t.radius.xs)
        .border(t.space.hairline, t.roles.border.control.paint())
        .child(
            text(words.into())
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
        .self_center()
}

/// Done, as colour, mark and word: Installed, Granted.
/// A step that is settled: a neutral check and its word, not the `done`
/// status mark, which means an agent's unseen result.
fn good(word: &'static str, t: &Tokens) -> El {
    let ink = t.roles.text.dim.paint();
    row()
        .gap(t.space.s1)
        .items_center()
        .child(
            rune::icon(&icons::CHECK, t.icon.size.sm)
                .color(ink)
                .a11y_hidden(),
        )
        .child(text(word).font(t.ty.caption).color(ink))
}

/// Back and Continue, under every step but the first and last.
fn nav(desk: &Desk, t: &Tokens) -> Option<El> {
    let step = desk.onboarding.step;
    if matches!(step, Step::Welcome | Step::Done) {
        return None;
    }
    let back = super::icon_press(
        &icons::ARROW_LEFT,
        "Back",
        "onboarding-back",
        t,
        Desk::onboarding_back,
    )
    .focusable(true);
    Some(
        row()
            .pt(t.space.s3)
            .gap(t.space.s3)
            .items_center()
            .child(back)
            .child(
                button(
                    "onboarding-continue",
                    "Continue",
                    ButtonVariant::Submit,
                    Size::HERO,
                    t,
                )
                .on_press(Desk::onboarding_continue),
            ),
    )
}

/// Brand art at `size`: blank, at that size, until it decodes.
fn art(image: Option<&rune::Image>, size: f32) -> El {
    let frame = el().size(size, size);
    match image {
        Some(image) => frame.pixels(image.pixels()),
        None => frame,
    }
}

fn welcome(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    col()
        .w_full()
        .max_w(GEOMETRY.welcome_max)
        .gap(s.s3)
        .items_center()
        .child(art(desk.fox_image(), GEOMETRY.fox).a11y_hidden())
        .child(
            text("Welcome to phux")
                .font(t.ty.display.medium())
                .color(t.roles.text.text.paint())
                .align(Align::Center)
                .role("heading")
                .level(1)
                .wrap(),
        )
        .child(
            text(
                "Keep your sessions and coding agents together. Start by choosing how phux looks.",
            )
            .font(t.ty.lead)
            .color(t.roles.text.dim.paint())
            .align(Align::Center)
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .pt(s.s2)
                .gap(s.s2)
                .flex_wrap()
                .justify_center()
                .items_center()
                .child(
                    button(
                        "onboarding-continue",
                        "Choose appearance",
                        ButtonVariant::Submit,
                        Size::HERO,
                        t,
                    )
                    .on_press(Desk::onboarding_continue),
                )
                .child(
                    button(
                        "onboarding-skip",
                        "Skip for now",
                        ButtonVariant::Ghost,
                        Size::LARGE,
                        t,
                    )
                    .on_press(Desk::skip_onboarding),
                ),
        )
}

/// A single raised surface for a step's choices.
fn panel(t: &Tokens) -> El {
    let s = &t.space;
    col()
        .w_full()
        .max_w(GEOMETRY.panel_max)
        .padding(s.s4)
        .gap(s.s4)
        .radius(t.radius.lg)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint())
}

fn note(words: impl Into<String>, t: &Tokens) -> El {
    text(words.into())
        .font(t.ty.body)
        .color(t.roles.text.dim.paint())
        .align(Align::Center)
        .wrap()
}

const UPDATE: &str = "Update phux to enable this.";
