//! How the terminal's cells look: contrast, padding colour, the extended
//! palette, the cursor, line height and weight, and Display P3.
use phux_config_core::rune::{BlinkSpeed, CursorBlink, CursorShape, PaddingColor};

use super::{Category, Desk, Row, Spec, always, controls, never};
use crate::desk::{CURSOR_THICKNESSES, FONT_WEIGHTS};

pub(super) const CONTRAST: Spec = Spec {
    category: Category::Terminal,
    title: "Improve text contrast",
    detail: |_| {
        "Lightens or darkens text that barely reads on its background, keeping its hue. \
         Increase Contrast in the system's accessibility settings asks for more."
    },
    aliases: "minimum contrast legible readable dim faint accessibility colors colours",
    shown: always,
    managed: |d| d.file.minimum_contrast.is_some(),
    row: Row::Switch {
        key: "set-min-contrast",
        on: |d| d.settings.terminal.min_contrast > 1.0,
        press: Desk::toggle_min_contrast,
    },
};

pub(super) const PADDING: Spec = Spec {
    category: Category::Terminal,
    title: "Fill padding with program colors",
    detail: |_| {
        "Extends a full-screen program's background into the space around the text. \
         Automatic does it beside each row the program colored edge to edge."
    },
    aliases: "padding background extend border margin colour vim htop",
    shown: always,
    managed: |d| d.file.padding_color.is_some(),
    row: Row::Link {
        key: "settings-padding-color",
        value: |d| {
            match d.settings.terminal.padding {
                PaddingColor::Auto => "Automatic",
                PaddingColor::Always => "Always",
                PaddingColor::Off => "Off",
            }
            .to_owned()
        },
        press: Desk::next_padding_color,
        opens: false,
    },
};

pub(super) const EXTENDED_PALETTE: Spec = Spec {
    category: Category::Terminal,
    title: "Generate the extended palette",
    detail: |_| {
        "Generate colors 16 through 255 from this theme. Turn off to use the default xterm \
         palette."
    },
    aliases: "256 colors colours palette xterm cube theme harmonious",
    shown: always,
    managed: |d| d.file.extended_palette.is_some(),
    row: Row::Switch {
        key: "set-extended-palette",
        on: |d| d.settings.terminal.extended_palette,
        press: Desk::toggle_extended_palette,
    },
};

pub(super) const CURSOR: Spec = Spec {
    category: Category::Terminal,
    title: "Cursor",
    detail: |_| "Program follows what the program asks for; a shape ignores its requests.",
    aliases: "cursor shape style block bar beam underline caret",
    shown: always,
    managed: |d| d.file.cursor_style.is_some(),
    row: Row::Link {
        key: "settings-cursor-style",
        value: |d| {
            match d.settings.terminal.cursor_style {
                CursorShape::Program => "Program",
                CursorShape::Block => "Block",
                CursorShape::Bar => "Bar",
                CursorShape::Underline => "Underline",
            }
            .to_owned()
        },
        press: Desk::next_cursor_style,
        opens: false,
    },
};

pub(super) const CURSOR_BLINK: Spec = Spec {
    category: Category::Terminal,
    title: "Cursor blink",
    detail: |_| "How a cursor the program asks to blink blinks. Off keeps it steady.",
    aliases: "cursor blink speed blinking steady flash caret motion",
    shown: always,
    managed: |d| d.file.cursor_blink.is_some(),
    row: Row::Link {
        key: "settings-cursor-blink",
        value: |d| match d.settings.terminal.cursor_blink {
            CursorBlink::Speed(speed) => match speed {
                BlinkSpeed::Program => "Program",
                BlinkSpeed::Off => "Off",
                BlinkSpeed::Slow => "Slow",
                BlinkSpeed::Normal => "Normal",
                BlinkSpeed::Fast => "Fast",
            }
            .to_owned(),
            // As the cursor blinks: held to 100 to 2000 ms.
            CursorBlink::Millis(_) => {
                let ms = d.settings.terminal.blink_millis().unwrap_or_default();
                format!("{ms} ms")
            }
        },
        press: Desk::next_cursor_blink,
        opens: false,
    },
};

pub(super) const CURSOR_THICKNESS: Spec = Spec {
    category: Category::Terminal,
    title: "Cursor thickness",
    detail: |_| "How thick a bar or underline cursor draws.",
    aliases: "cursor thickness width weight bar underline caret thin thick",
    shown: always,
    managed: |d| d.file.cursor_thickness.is_some(),
    row: Row::Link {
        key: "settings-cursor-thickness",
        value: |d| {
            let chosen = d.settings.terminal.cursor_thickness;
            (CURSOR_THICKNESSES.iter().find(|(t, _)| *t == chosen)).map_or_else(
                || format!("{:.1} pt", chosen.unwrap_or_default()),
                |(_, name)| (*name).to_owned(),
            )
        },
        press: Desk::next_cursor_thickness,
        opens: false,
    },
};

pub(super) const CURSOR_ROUNDED: Spec = Spec {
    category: Category::Terminal,
    title: "Rounded cursor",
    detail: |_| "Round the cursor's corners.",
    aliases: "cursor rounded corners radius caret soft",
    shown: always,
    managed: |d| d.file.cursor_rounded.is_some(),
    row: Row::Switch {
        key: "set-cursor-rounded",
        on: |d| d.settings.terminal.cursor_rounded,
        press: Desk::toggle_cursor_rounded,
    },
};

pub(super) const CURSOR_SMOOTH: Spec = Spec {
    category: Category::Terminal,
    title: "Smooth cursor movement",
    detail: |_| "The cursor glides to where it moves. Reduce Motion keeps it jumping.",
    aliases: "cursor smooth movement glide animate animation motion caret",
    shown: always,
    managed: |d| d.file.cursor_smooth.is_some(),
    row: Row::Switch {
        key: "set-cursor-smooth",
        on: |d| d.settings.terminal.cursor_smooth,
        press: Desk::toggle_cursor_smooth,
    },
};

pub(super) const TERMINAL_PREVIEW: Spec = Spec {
    category: Category::Terminal,
    title: "Preview",
    detail: |_| "How a pane's text and cursor look with these settings.",
    aliases: "preview sample example cursor line height text",
    shown: always,
    managed: never,
    row: Row::Own {
        value: |_| String::new(),
        view: |_, d, t| controls::terminal_preview(d, t),
    },
};

pub(super) const LINE_HEIGHT: Spec = Spec {
    category: Category::Terminal,
    title: "Line height",
    detail: |_| "Space between a pane's lines, from 1.0 to 2.0 times the text size.",
    aliases: "line spacing leading cell height typography",
    shown: always,
    managed: |d| d.file.line_height.is_some(),
    row: Row::Own {
        value: |d| format!("{:.2}", d.settings.terminal.line_height),
        view: |_, d, t| controls::line_height(d, t),
    },
};

pub(super) const FONT_WEIGHT: Spec = Spec {
    category: Category::Terminal,
    title: "Font weight",
    detail: |_| "The stroke weight of a pane's text. Bold text is heavier still.",
    aliases: "font weight light regular medium semibold bold stroke typography",
    shown: always,
    managed: |d| d.file.font_weight.is_some(),
    row: Row::Link {
        key: "settings-font-weight",
        value: |d| {
            let weight = d.settings.terminal.font_weight;
            (FONT_WEIGHTS.iter().find(|(w, _)| *w == weight))
                .map_or_else(|| weight.to_string(), |(_, name)| (*name).to_owned())
        },
        press: Desk::next_font_weight,
        opens: false,
    },
};

pub(super) const DISPLAY_P3: Spec = Spec {
    category: Category::Terminal,
    title: "Display P3 colors",
    detail: |_| {
        "Read theme and program colors as Display P3, like Ghostty's window-colorspace, for \
         richer color on wide-gamut displays. Applies the next time Phux Rune opens."
    },
    aliases: "p3 wide gamut color space colorspace saturation display",
    shown: |_| cfg!(target_os = "macos"),
    managed: |d| d.file.display_p3.is_some(),
    row: Row::Switch {
        key: "set-display-p3",
        on: |d| d.settings.terminal.display_p3,
        press: Desk::toggle_display_p3,
    },
};

/// The Font features row's value: a preset's name, or Custom for a list
/// `[rune] font-features` sets.
pub(super) fn font_features(desk: &Desk) -> String {
    let chosen = desk.settings.font_features;
    (crate::grid::FONT_FEATURES.iter())
        .find(|(_, f)| *f == chosen)
        .map_or("Custom", |(name, _)| name)
        .to_owned()
}
