//! The `[theme]` slot vocabulary: every chrome colour slot the renderer
//! reads, and the colour syntax it accepts.
//!
//! `[theme]` is free-form in the schema (a `slot -> color` map), so the
//! vocabulary lives here: the settings page lists [`SLOT_SPECS`], `phux
//! config check` flags names outside it and colours [`is_color`] rejects, and
//! phux-tui's `Theme` is pinned to both by agreement tests.

use crate::settings::{Applies, SettingKind, SettingSection, SettingSpec};

/// Whether `name` is a `[theme]` colour slot (not a reserved selector key).
#[must_use]
pub fn is_slot(name: &str) -> bool {
    SLOT_SPECS.iter().any(|spec| spec.leaf() == name)
}

/// Every slot name, in [`SLOT_SPECS`] order (for did-you-mean suggestions).
#[must_use]
pub fn slot_names() -> Vec<&'static str> {
    SLOT_SPECS
        .iter()
        .map(|spec| spec.key.strip_prefix("theme.").unwrap_or(spec.key))
        .collect()
}

/// Whether the renderer can parse `spec` as a slot colour.
///
/// Accepts a named colour (`cyan`, `light-red`, `bright_blue`, `grey`,
/// `reset`, ...), an indexed colour (`0` to `255`), or `#rrggbb`. Mirrors
/// ratatui's `Color::from_str`; phux-tui pins the agreement with a test.
#[must_use]
pub fn is_color(spec: &str) -> bool {
    is_named_color(spec) || spec.parse::<u8>().is_ok() || is_hex_color(spec)
}

/// The same normalization and name table as ratatui's `Color::from_str`.
fn is_named_color(spec: &str) -> bool {
    let normalized = spec
        .to_lowercase()
        .replace([' ', '-', '_'], "")
        .replace("bright", "light")
        .replace("grey", "gray")
        .replace("silver", "gray")
        .replace("lightblack", "darkgray")
        .replace("lightwhite", "white")
        .replace("lightgray", "white");
    matches!(
        normalized.as_str(),
        "reset"
            | "black"
            | "red"
            | "green"
            | "yellow"
            | "blue"
            | "magenta"
            | "cyan"
            | "gray"
            | "darkgray"
            | "lightred"
            | "lightgreen"
            | "lightyellow"
            | "lightblue"
            | "lightmagenta"
            | "lightcyan"
            | "white"
    )
}

/// `#rrggbb`, parsed the way ratatui parses it.
fn is_hex_color(spec: &str) -> bool {
    if !spec.starts_with('#') || spec.len() != 7 {
        return false;
    }
    [1..3, 3..5, 5..7].into_iter().all(|range| {
        spec.get(range)
            .is_some_and(|byte| u8::from_str_radix(byte, 16).is_ok())
    })
}

const fn color_slot(key: &'static str, summary: &'static str, detail: &'static str) -> SettingSpec {
    SettingSpec {
        key,
        section: SettingSection::Theme,
        kind: SettingKind::Color,
        summary,
        detail,
        applies: Applies::LiveReload,
    }
}

/// The theme slots as settings-page rows (ADR-0101), one per colour slot the
/// renderer reads. Every slot reloads live.
pub const SLOT_SPECS: &[SettingSpec] = &[
    color_slot(
        "theme.accent",
        "Focus: titles, query caret, active tab",
        "The one focus hue (the house look's accent.accent_text): modal titles, the palette's query caret, the active window tab, and the focused pane's frame and label. Never a status colour.",
    ),
    color_slot(
        "theme.chord",
        "Keybinding chords in help and which-key",
        "Body text drawn bold, so the keys you press never borrow a status hue (agent_working used to share it).",
    ),
    color_slot(
        "theme.action",
        "Action labels on the host background",
        "Labels drawn on the terminal's own background. Tracks accent.",
    ),
    color_slot(
        "theme.dim",
        "Sub-lines, affordances, inactive tabs",
        "The recessive text register (text.dim): branch sub-lines, affordances, empty-state placeholders, inactive window tabs. Recessive still clears 4.5:1 against surface.",
    ),
    color_slot(
        "theme.border",
        "Modal borders and the sidebar rule",
        "Rules and modal borders (text.faint) read as structure, never content, and still clear 4.5:1 against surface. divider tracks it so every rule in the chrome is one material.",
    ),
    color_slot(
        "theme.title",
        "Titles that diverge from body text",
        "Alias slot for window and section titles when a theme wants them to differ from text. Tracks text by default.",
    ),
    color_slot(
        "theme.section_header",
        "Section headings inside help and pickers",
        "The dim category headers of grouped discovery surfaces, legible as headings without competing with accent. Tracks dim.",
    ),
    color_slot(
        "theme.error",
        "Error and alarm text",
        "The failed status tone, solved to 4.5:1 on surface rather than ANSI Red, which maps to wildly different hues across terminal palettes. agent_failed tracks it.",
    ),
    color_slot(
        "theme.text",
        "Body copy on a filled surface panel",
        "Modal body text (text.text). A panel supplies its own background (surface), so its copy must supply its own foreground or it inverts on a light terminal.",
    ),
    color_slot(
        "theme.surface",
        "Modal interior background",
        "The panel fill (layer.sidebar) that makes an overlay read as a surface floating over the panes. Set reset for a transparent modal.",
    ),
    color_slot(
        "theme.shadow",
        "Modal drop shadow",
        "The one-cell band below and right of a floating modal. Shipped as reset (no shadow). Set a dark colour to opt in.",
    ),
    color_slot(
        "theme.selection_fg",
        "Selected row foreground",
        "Foreground of a selected list row and the copy-mode strip (selection.fg), 4.5:1 on selection_bg.",
    ),
    color_slot(
        "theme.selection_bg",
        "Selected row background",
        "Background of a selected list row and the copy-mode strip (selection.bg). Without colour, reverse video marks the selection instead.",
    ),
    color_slot(
        "theme.attention",
        "Needs-you chrome",
        "The needs-you tone (status.needs_you): the status-bar mark and count, the asked marker, and the hot rows of the fleet dashboard. agent_blocked tracks it.",
    ),
    color_slot(
        "theme.sidebar_section",
        "Sidebar zone headers and quiet marks",
        "The needs-you, here, and spaces zone headers of the sidebar, its affordance glyphs, and the unknown and ended marks (text.faint). Tracks border.",
    ),
    color_slot(
        "theme.agent_idle",
        "Sidebar agent row while idle",
        "An agent that is waiting for nothing and doing nothing (status.idle).",
    ),
    color_slot(
        "theme.agent_working",
        "Sidebar agent row while working",
        "An agent mid-task (status.working). Distinct from chord, so working never reads as a key to press.",
    ),
    color_slot(
        "theme.agent_blocked",
        "Sidebar agent row while it needs you",
        "An agent waiting on you (status.needs_you). Tracks attention: a blocked agent and an attention marker are one fact seen from two places.",
    ),
    color_slot(
        "theme.agent_done",
        "Sidebar agent row when done",
        "An agent that finished its task (status.done). No longer the accent, so done never reads as focus.",
    ),
    color_slot(
        "theme.agent_failed",
        "A pane that failed",
        "A pane that exited nonzero, crashed, or lost its host (status.failed): the cross mark and its exit code. Tracks error.",
    ),
    color_slot(
        "theme.divider",
        "Pane rules off the focused frame",
        "The recessive structural tone of the pane grid (text.faint). Tracks border.",
    ),
    color_slot(
        "theme.divider_focus",
        "The focused pane's own rules",
        "The focused pane's frame, also bold. Tracks accent.",
    ),
    color_slot(
        "theme.pane_title",
        "An unfocused pane's rail label",
        "The label inset into an unfocused pane's top rule. Tracks dim.",
    ),
    color_slot(
        "theme.pane_title_focus",
        "The focused pane's rail label",
        "The focused pane's label, also bold. Tracks accent.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_and_typos_are_not_slots() {
        for reserved in crate::theme::RESERVED_KEYS {
            assert!(!is_slot(reserved), "{reserved} is a selector, not a slot");
        }
        assert!(!is_slot("acent"));
    }

    #[test]
    fn color_syntax() {
        for good in [
            "cyan",
            "Light-Red",
            "bright_blue",
            "grey",
            "reset",
            "12",
            "#1E66f5",
        ] {
            assert!(is_color(good), "{good}");
        }
        for bad in [
            "",
            "#12345",
            "#1234567",
            "#gggggg",
            "256",
            "-1",
            "teal",
            "rgb(1,2,3)",
        ] {
            assert!(!is_color(bad), "{bad}");
        }
    }
}
