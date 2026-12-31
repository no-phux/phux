//! [`CATALOG`](super::CATALOG) rows for `[rune]`: the keys that the 2.0
//! desktop app reads. The table has more, for the older app alone.

use super::{Applies, SettingKind, SettingSection, SettingSpec};

/// A row; the app watches the file, so all of them apply by themselves.
const fn row(
    key: &'static str,
    kind: SettingKind,
    summary: &'static str,
    detail: &'static str,
) -> SettingSpec {
    SettingSpec {
        key,
        section: SettingSection::Rune,
        kind,
        summary,
        detail,
        applies: Applies::LiveReload,
    }
}

/// The sound of a status that `[notifications] sound` counts for as well.
const SOUND: &str = "true is the system's alert sound, false is silent. Otherwise the name of a system \
                     sound, such as `Glass`, or a file that starts with `/` or `~/`. Unset follows \
                     `notifications.sound`.";

pub(super) const ROWS: &[SettingSpec] = &[
    row(
        "rune.font-family",
        SettingKind::OptionalText,
        "The terminal font, or several with commas: the first one there is used",
        "The names as Settings lists them, such as `JetBrains Mono, Menlo`. Unset is the \
         font that comes with the app.",
    ),
    row(
        "rune.font-size",
        SettingKind::OptionalNumber { min: 8, max: 32 },
        "Text size in points, 8 to 32; 13 when unset",
        "The 2.0 app rounds it to a whole point. Bigger Text and Smaller Text in the app \
         write this key too.",
    ),
    row(
        "rune.line-height",
        SettingKind::OptionalNumber { min: 1, max: 2 },
        "Line height as a multiple of the text size, 1 to 2",
        "Unset is the usual height of the app.",
    ),
    row(
        "rune.minimum-contrast",
        SettingKind::OptionalNumber { min: 1, max: 21 },
        "The least contrast of text on its background, 1 to 21",
        "WCAG's ratio: dimmer text is made lighter or darker until it reads. Unset and 1 \
         change no colour.",
    ),
    row(
        "rune.bold-is-bright",
        SettingKind::OptionalBool,
        "Draw bold text in colours 0 to 7 in the bright ones, 8 to 15",
        "Off when unset. Text with a colour outside those keeps it.",
    ),
    row(
        "rune.ground",
        SettingKind::OptionalChoice(&["flat", "gradient", "image"]),
        "What the app lies on: flat, gradient or image",
        "flat is the theme's colour, and what unset means. image is the picture of \
         `rune.ground-image`, and flat while that names none.",
    ),
    row(
        "rune.ground-image",
        SettingKind::OptionalText,
        "The picture that `ground = \"image\"` shows, scaled to cover the app",
        "A file: its path starts with `/` or `~/`.",
    ),
    row(
        "rune.glass",
        SettingKind::OptionalInteger { min: 0, max: 100 },
        "How much shows through the theme's colour, in percent",
        "With a picture it is how much of that shows, and unset is as much as the text \
         allows. Without one it is how much of the desktop shows, and unset is 0.",
    ),
    row(
        "rune.cursor-style",
        SettingKind::OptionalChoice(&["program", "block", "bar", "underline"]),
        "The cursor's shape: program, block, bar or underline",
        "In the 2.0 app program is a block, and a program that asks for a bar or an \
         underline gets it whatever is set.",
    ),
    row(
        "rune.cursor-blink",
        SettingKind::OptionalChoice(&["program", "off", "slow", "normal", "fast"]),
        "Whether the cursor blinks when a program asks for it",
        "off never blinks. The speeds are for the older app: the 2.0 app reads only off. The \
         file also takes a phase in milliseconds.",
    ),
    row(
        "rune.copy-on-select",
        SettingKind::OptionalBool,
        "Copy a selection to the clipboard as soon as it is made",
        "Off when unset.",
    ),
    row(
        "rune.option-as-meta",
        SettingKind::OptionalChoice(&["off", "both", "left", "right"]),
        "Which Option keys send Alt instead of typing characters",
        "For a Mac. Off when unset.",
    ),
    row(
        "rune.secure-input",
        SettingKind::OptionalBool,
        "Keep other apps from reading what you type at a password prompt",
        "For a Mac. On when unset.",
    ),
    row(
        "rune.notifications",
        SettingKind::OptionalBool,
        "Let the desktop app post system notifications",
        "On when unset. In the 2.0 app `notifications.mode` wins over it when your file has \
         that.",
    ),
    row(
        "rune.menu-bar-icon",
        SettingKind::OptionalBool,
        "Show an icon in the menu bar",
        "For a Mac. Off when unset.",
    ),
    row(
        "rune.new-window-screen",
        SettingKind::OptionalChoice(&["current", "mouse", "main"]),
        "The screen a new app window opens on: current, mouse or main",
        "For a Mac. mouse is the screen with the pointer, main the main display. current, \
         beside the newest window, when unset.",
    ),
    row(
        "rune.quick-terminal",
        SettingKind::OptionalText,
        "The key that shows and hides the quick terminal",
        "A chord such as `ctrl+backquote`; `none` and unset leave it off. In the 2.0 app \
         `quick-key` in desktop.toml wins over it, which its Settings page writes.",
    ),
    row(
        "rune.activity.blocked.sound",
        SettingKind::OptionalSound,
        "The sound when an agent is blocked or asks you something",
        SOUND,
    ),
    row(
        "rune.activity.failed.sound",
        SettingKind::OptionalSound,
        "The sound when a command fails",
        SOUND,
    ),
    row(
        "rune.activity.done.sound",
        SettingKind::OptionalSound,
        "The sound when an agent finishes",
        SOUND,
    ),
    row(
        "rune.activity.bell.sound",
        SettingKind::OptionalSound,
        "The sound of a program's bell",
        "true is the system's alert sound. Otherwise the name of a system sound, such as \
         `Glass`, or a file that starts with `/` or `~/`. Silent when unset, whatever \
         `notifications.sound` says.",
    ),
];
