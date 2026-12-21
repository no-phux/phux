//! The few reusable settings controls. Shared switches also serve Updates
//! and onboarding.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::RECORDER as GEOMETRY;
use rune::{El, col, el, row, text};
use rune_kit::{ControlSize, Switch};

use super::{primary, secondary};
use crate::desk::Desk;
use crate::desk::INTERFACE_SIZES;
use crate::grid::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Level, ListRow, Rhythm, Rule, grown, heading, pressable};

/// Rows share the page surface, with inset rules between neighbors.
pub(super) fn rows(rows: Vec<El>, t: &Tokens) -> El {
    let mut group = col().w_full();
    let rule = if t.touch() && !t.increased_contrast && !t.forced {
        Rule::Muted
    } else {
        Rule::Strong
    };
    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            group = group.child(rule.inset(t.space.s4, t));
        }
        group = group.child(item);
    }
    group
}

/// A switch row: what it sets, and the kit switch that shows it.
/// `K` is the row's key and `P` its press, so a row built from data (a
/// lab) can carry its own.
pub(in crate::ui) struct Toggle<K = &'static str, P = fn(&mut Desk)> {
    pub(in crate::ui) key: K,
    pub(in crate::ui) title: &'static str,
    pub(in crate::ui) detail: &'static str,
    pub(in crate::ui) on: bool,
    pub(in crate::ui) press: P,
    /// Off, the row takes no press and draws the kit's disabled switch.
    pub(in crate::ui) enabled: bool,
}

/// The whole row is the switch (role, name, description, checked), so a
/// press anywhere on it flips it; the kit `Switch` draws the track and
/// stays out of the tree and the Tab order.
pub(in crate::ui) fn toggle<K, P>(toggle: Toggle<K, P>, t: &Tokens) -> El
where
    K: Into<String>,
    P: Fn(&mut Desk) + 'static,
{
    let track = Switch::new(toggle.on)
        .label(toggle.title)
        .hide_label()
        .control_size(ControlSize::Mini)
        .disabled(!toggle.enabled)
        .build(t.controls(!toggle.enabled))
        .focusable(false)
        .a11y_hidden();
    let phone = t.touch();
    ListRow::new(toggle.key, toggle.title, Rhythm::form(phone))
        .detail(toggle.detail, t)
        .description(toggle.detail)
        .role("switch")
        .trailing(track)
        .disabled(!toggle.enabled)
        .on_press(toggle.press)
        .build(t)
        .checked(toggle.on)
}

/// A row with a shortcut recorder: the quick terminal's chord, live, and
/// what holds it when it's refused. Off, or set in the file, it's disabled.
pub(super) fn shortcut(desk: &Desk, title: &'static str, detail: &'static str, t: &Tokens) -> El {
    let quick = &desk.quick_chord;
    let owner = quick.owner.clone();
    let words = move |error: &rune::ShortcutError, chord: Option<&rune::Shortcut>| {
        crate::desk::quick::refusal(error, chord, owner.as_deref())
    };
    let detail = if !quick.on && desk.file.quick_terminal.is_none() {
        "Turn on Quick terminal to record its shortcut."
    } else {
        detail
    };
    let recorder =
        rune_kit::ShortcutRecorder::new("set-quick-chord", &quick.recorder, |d: &mut Desk| {
            &mut d.quick_chord.recorder
        })
        .label(title)
        .on_change(|d: &mut Desk, next, _| d.record_quick_chord(next))
        .error_message(words)
        .width(GEOMETRY.recorder_w)
        .disabled(!quick.on || desk.file.quick_terminal.is_some())
        .build(&t.kit);
    ListRow::new("quick-chord", title, Rhythm::form(t.touch()))
        .detail(detail, t)
        .description(detail)
        .trailing(recorder)
        .build(t)
}

pub(super) fn text_size(desk: &Desk, t: &Tokens, detail: &'static str) -> El {
    stepper(
        t,
        &Stepper {
            key: "text",
            title: "Text size",
            detail,
            shown: format!("{:.0} pt", desk.settings.font_size),
            value: f64::from(desk.settings.font_size),
            range: (f64::from(MIN_FONT_SIZE), f64::from(MAX_FONT_SIZE)),
            step_by: 1.0,
            step: |d, steps| d.zoom(Some(d.settings.font_size + steps as f32)),
            limit: |d, max| d.zoom(Some(if max { MAX_FONT_SIZE } else { MIN_FONT_SIZE })),
        },
    )
}

pub(super) fn line_height(desk: &Desk, t: &Tokens, detail: &'static str) -> El {
    let (low, high) = crate::grid::LINE_HEIGHTS;
    stepper(
        t,
        &Stepper {
            key: "line-height",
            title: "Line height",
            detail,
            shown: format!("{:.2}", desk.settings.terminal.line_height),
            value: f64::from(desk.settings.terminal.line_height),
            range: (f64::from(low), f64::from(high)),
            step_by: 0.05,
            step: Desk::step_line_height,
            limit: |d, max| {
                let (low, high) = crate::grid::LINE_HEIGHTS;
                d.set_line_height(if max { high } else { low });
            },
        },
    )
}

pub(super) fn interface_size(desk: &Desk, t: &Tokens, detail: &'static str) -> El {
    let sizes = INTERFACE_SIZES;
    stepper(
        t,
        &Stepper {
            key: "interface",
            title: "Interface size",
            detail,
            shown: format!("{}%", desk.settings.interface_size),
            value: f64::from(desk.settings.interface_size),
            range: (f64::from(sizes[0]), f64::from(sizes[sizes.len() - 1])),
            step_by: 1.0,
            step: Desk::step_interface_size,
            limit: |d, max| {
                let last = INTERFACE_SIZES[INTERFACE_SIZES.len() - 1];
                d.set_interface_size(Some(if max { last } else { INTERFACE_SIZES[0] }));
            },
        },
    )
}

/// A value with − and + beside it, which `VoiceOver` steps as one control.
struct Stepper {
    /// `{key}-size`, `{key}-smaller` and `{key}-bigger`.
    key: &'static str,
    title: &'static str,
    detail: &'static str,
    shown: String,
    value: f64,
    range: (f64, f64),
    /// What one `on_step` increment is worth to assistive technology.
    step_by: f64,
    step: fn(&mut Desk, i32),
    limit: fn(&mut Desk, bool),
}

/// A stepper: − value +, with tabular figures, over its help. The phone
/// uses flat buttons with their own touch targets; desktop keeps the shared
/// control outline.
fn step_controls(t: &Tokens, spec: &Stepper) -> El {
    let s = &t.space;
    let phone = t.touch();
    let (button_w, button_h, glyph_font) = if phone {
        (
            s.touch_min,
            grown(t.ty.lead, s.s2).max(s.touch_min),
            t.ty.lead,
        )
    } else {
        (t.icon.button.md, s.row_h, t.ty.label)
    };
    let button = |glyph: &'static str, name: String, key: String, by: i32| {
        let step = spec.step;
        let control = pressable(key, t)
            .size(button_w, button_h)
            .focusable(true)
            .radius(t.radius.full)
            .center()
            .label(name)
            .on_press(move |d: &mut Desk| step(d, by))
            .child(
                text(glyph)
                    .font(glyph_font)
                    .color(t.roles.text.text.paint())
                    .a11y_hidden(),
            );
        crate::ui::rows::inset_ring(control, t)
    };
    let lower = spec.title.to_lowercase();
    let value = el().min_w(t.icon.button.lg).center().child(
        text(spec.shown.clone())
            .font(if phone {
                secondary(t).figures()
            } else {
                t.ty.caption.figures()
            })
            .color(t.roles.text.text.paint())
            .a11y_hidden(),
    );
    let controls = row()
        .items_center()
        .child(button(
            "−",
            format!("Smaller {lower}").replace(" size", ""),
            format!("{}-smaller", spec.key),
            -1,
        ))
        .child(value)
        .child(button(
            "+",
            format!("Larger {lower}").replace(" size", ""),
            format!("{}-bigger", spec.key),
            1,
        ));
    if phone && !t.increased_contrast && !t.forced {
        controls
    } else {
        controls
            .padding(s.hairline)
            .radius(t.radius.full)
            .border(s.hairline, t.roles.border.control.paint())
    }
}

fn stepper(t: &Tokens, spec: &Stepper) -> El {
    let s = &t.space;
    let phone = t.touch();
    let (step, limit) = (spec.step, spec.limit);
    let controls = step_controls(t, spec);
    let title = text(spec.title)
        .font(primary(t))
        .color(t.roles.text.text.paint())
        .a11y_hidden()
        .min_w(0.0)
        .wrap();
    // Reserve the preferred label width so the controls wrap as a unit.
    let title = if phone {
        title
            .w(super::GEOMETRY.phone_title_min * t.type_scale)
            .shrink()
    } else {
        title
    };
    let detail = text(spec.detail)
        .font(secondary(t))
        .color(t.roles.text.dim.paint())
        .wrap()
        .min_w(0.0)
        .a11y_hidden();
    let body = if phone {
        let top = row()
            .w_full()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap(s.s2)
            .child(title)
            .child(controls);
        col().w_full().gap(s.s0_5).child(top).child(detail.w_full())
    } else {
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(s.s0_5)
            .child(title.w_full())
            .child(detail.w_full());
        row()
            .w_full()
            .gap(s.s3)
            .items_center()
            .child(words)
            .child(controls)
    };
    let row = col()
        .key(format!("{}-size", spec.key))
        .w_full()
        .min_w(0.0)
        .min_h(s.touch_min)
        .px(s.s4)
        .py(if phone { s.s2 } else { s.s3 })
        .label(spec.title)
        .description(spec.detail)
        .focusable(true)
        .range_value(spec.value, spec.range.0, spec.range.1)
        .range_step(spec.step_by)
        .a11y_value(spec.shown.clone())
        .on_step(move |d: &mut Desk, steps, _| step(d, steps))
        .on_step_limit(move |d: &mut Desk, max, _| limit(d, max))
        .child(body);
    crate::ui::rows::inset_ring(row.radius(t.radius.sm), t)
}

/// An accent that keeps its hue while clearing AA on `ground`, falling back
/// to black or white when the accent itself cannot read there.
fn readable_accent(accent: rune::Color, ground: rune::Color) -> rune::Color {
    if crate::theme::contrast(accent, ground) >= 4.5 {
        accent
    } else {
        crate::theme::on_fill(ground)
    }
}

/// The chosen theme as a terminal shows it: its own ground and ink (terminal
/// content, not chrome), the prompt in the window's legible accent.
pub(super) fn preview(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    let (bg, fg) = desk.settings.theme.map_or_else(
        || (r.layer.ground.paint(), r.text.text.paint()),
        |theme| {
            (
                crate::theme::color(theme.background),
                crate::theme::color(theme.foreground),
            )
        },
    );
    let prompt = readable_accent(r.accent.accent_text.paint(), bg);
    col()
        .key("settings-preview")
        .w_full()
        .gap(s.s2)
        .child(heading(Level::Group, "Preview", t.touch(), t).px(s.s4))
        .child(
            col()
                .w_full()
                .padding(s.s4)
                .gap(s.s2)
                .radius(t.radius.md)
                .fill(bg)
                .role("group")
                .label("Terminal preview")
                .child(
                    text("~/workspace  ·  main")
                        .font(secondary(t).machine())
                        .color(fg)
                        .wrap(),
                )
                .child(
                    text("❯ phux attach")
                        .font(primary(t).machine())
                        .color(prompt)
                        .wrap(),
                )
                .child(
                    text("Attached to workspace")
                        .font(secondary(t).machine())
                        .color(fg)
                        .wrap(),
                ),
        )
        .child(
            text("Your theme applies to the interface and terminal. Programs can use their own colours.")
                .font(secondary(t))
                .color(r.text.dim.paint())
                .wrap()
                .px(s.s4),
        )
}

/// The terminal as these settings draw it: a few lines at its own text
/// size and line height, on its own colours, ending in its cursor with the
/// shape, thickness and corners chosen here. It changes as they do.
pub(super) fn terminal_preview(desk: &Desk, detail: &'static str, t: &Tokens) -> El {
    use phux_client_runtime::publication::{CursorStyle, Rgb};
    let s = &t.space;
    let m = desk.metrics();
    let theme = desk.terminal_theme();
    let rgb = |[r, g, b]: [u8; 3]| crate::grid::color(Rgb { r, g, b });
    let (ground, ink) = (rgb(theme.background), rgb(theme.foreground));
    let face = primary(t).machine().regular().at(m.font_size).lh(m.cell_h);
    let line = |words: &'static str| {
        row()
            .h(m.cell_h)
            .items_center()
            .child(text(words).font(face).color(ink))
    };
    let shape = (desk.settings.terminal.forced_cursor()).unwrap_or(CursorStyle::Block);
    let cursor = crate::grid::sample_cursor(&m, shape, rgb(theme.cursor), desk.grid_ink(t));
    col()
        .key("settings-terminal-preview")
        .w_full()
        .px(s.s4)
        .gap(s.s2)
        .role("group")
        .label("Terminal preview")
        .description(detail)
        .child(
            col()
                .w_full()
                .padding(s.s4)
                .radius(t.radius.md)
                .continuous_corners()
                .fill(ground)
                .child(line("❯ ls"))
                .child(line("README.md  src  tests"))
                .child(line("❯ ").child(cursor)),
        )
        // Keep the first control within reach on small phones at AX5.
        // The preview's accessible description remains available at all sizes.
        .children((!t.touch() || !t.large_text()).then(|| {
            text(detail)
                .font(secondary(t))
                .color(t.roles.text.dim.paint())
                .wrap()
                .a11y_hidden()
        }))
}
