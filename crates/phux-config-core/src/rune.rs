//! `[rune]`: the desktop app's settings, for people who keep them in a file.

use serde::{Deserialize, Serialize};

mod activity;
mod keys;
pub use activity::{ActivityCfg, ActivityChannels, ActivitySound};
pub use keys::RuneKeys;

/// `[rune]` table: settings the Rune app otherwise keeps in its own prefs.
///
/// A key set here wins over the app's saved choice and cannot be changed
/// from Settings; an unset key stays the app's to remember.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct RuneCfg {
    /// Theme id, as the theme picker lists them; `""` follows the system.
    pub theme: Option<String>,
    /// Terminal text size in points each window starts at.
    pub font_size: Option<f32>,
    /// Size of the sidebar, tabs, palette and Settings in percent, 80 to
    /// 200; the terminal's text keeps `font-size`. 100 when unset.
    pub interface_size: Option<u16>,
    /// Terminal font family, or families tried in order before the built-in
    /// faces: a list, or one string with commas between names. `""` is the
    /// built-in face.
    #[serde(deserialize_with = "families")]
    #[schemars(with = "Option<Families>")]
    pub font_family: Option<String>,
    /// How much Liquid Glass shows through the window chrome on macOS, in
    /// percent: 0 is solid, 100 the most the chrome allows. 0 when unset.
    pub glass: Option<u8>,
    /// The sidebar's width in points, 160 to 480. Unset, it follows the
    /// window: about a quarter of its width, 208 to 264. Dragging the
    /// sidebar's edge sets it too; this key wins when a window opens.
    pub sidebar_width: Option<f32>,
    /// Post desktop notifications for agents that need attention.
    pub notifications: Option<bool>,
    /// Option sends Meta (Esc-prefixed) instead of composing characters.
    pub option_as_meta: Option<bool>,
    /// Copy a selection to the clipboard as soon as it is made.
    pub copy_on_select: Option<bool>,
    /// The wheel over a full-screen program that doesn't use the mouse sends
    /// arrow keys, unless the program resets DEC 1007. On when unset.
    pub wheel_arrows: Option<bool>,
    /// A mouse wheel's notches and Page Up/Down ease through history point
    /// by point instead of landing whole rows; Reduce Motion lands them
    /// whole either way. On when unset.
    pub smooth_scroll: Option<bool>,
    /// Trackpad gestures over the panes: spread two fingers over a pane to
    /// zoom it and pinch to restore it, double-tap with two fingers to
    /// toggle zoom, and swipe sideways from the sidebar's edge to show or
    /// hide it. On when unset.
    pub trackpad_gestures: Option<bool>,
    /// Ask before closing a terminal or tab with something running.
    pub confirm_close: Option<bool>,
    /// Bold text in ANSI colours 0 to 7 draws in the bright variant, 8 to
    /// 15, like xterm's `boldColors`. Off when unset; true colour never
    /// brightens.
    pub bold_is_bright: Option<bool>,
    /// The least contrast terminal text may have on its background, as
    /// WCAG's ratio from 1 to 21, like Ghostty's `minimum-contrast`: dimmer
    /// text is lightened or darkened until it reads. 1 (off) when unset;
    /// macOS Increase Contrast raises it to 4.5.
    pub minimum_contrast: Option<f32>,
    /// Whether a full-screen program's background fills the pane's padding:
    /// `"auto"` (beside each row the program colored edge to edge, no cell
    /// a Powerline glyph), `"always"` (every edge cell's color) or `"off"`.
    /// `"auto"` when unset.
    pub padding_color: Option<PaddingColor>,
    /// Generate palette colours 16 to 255 from the theme, so 256-colour
    /// programs match it. On when unset; `false` keeps xterm's palette.
    pub extended_palette: Option<bool>,
    /// The cursor's shape: `"program"` (whatever the program asks for),
    /// or `"block"`, `"bar"` or `"underline"`, which win over the program.
    pub cursor_style: Option<CursorShape>,
    /// How a cursor the program asked to blink blinks: `"program"` (Ghostty's
    /// 600 ms), `"off"` (never), `"slow"`, `"normal"`, `"fast"`, or a phase
    /// in milliseconds, 100 to 2000.
    pub cursor_blink: Option<CursorBlink>,
    /// The terminal's line height as a multiple of the text size, 1.0 to
    /// 2.0; 1.3 when unset.
    pub line_height: Option<f32>,
    /// Extra width per cell as a fraction of the text size, -0.2 to 0.5;
    /// 0 when unset.
    pub cell_width: Option<f32>,
    /// The terminal font's weight, 100 to 900; bold text is 300 heavier.
    /// 400 when unset.
    pub font_weight: Option<u16>,
    /// OpenType features for the terminal's text, such as `["zero",
    /// "cv02", "ss01 0"]`: a four-letter tag, optionally with a value.
    /// Ligature tags are ignored: monospace text never takes ligatures.
    #[serde(deserialize_with = "families")]
    #[schemars(with = "Option<Families>")]
    pub font_features: Option<String>,
    /// macOS: read theme and program colours as Display P3, like Ghostty's
    /// `window-colorspace = display-p3`, on a wide-colour window. Applies
    /// at the next launch. Off when unset.
    pub display_p3: Option<bool>,
    /// List the session used last first, instead of in the arranged order.
    pub recent_first: Option<bool>,
    /// macOS: buttons, switches and focus rings take the accent colour
    /// picked in System Settings instead of the theme's. Off when unset.
    pub system_accent: Option<bool>,
    /// Where the terminal tabs go: `"auto"` in the title bar while the
    /// sidebar is folded (the sidebar lists them while it shows), `"top"`
    /// always in the title bar, `"bottom"` under the panes, or `"hidden"`.
    pub tab_bar: Option<TabBar>,
    /// The title bar: `"shown"`, `"hover"` (hidden until the pointer reaches
    /// the window's top edge) or `"hidden"`.
    pub title_bar: Option<TitleBar>,
    /// How the window's springs move: `"natural"` (the default), `"snappy"`
    /// (a fifth quicker, the same bounce) or `"off"` (every change
    /// lands at once, as the system's Reduce Motion does).
    pub motion: Option<MotionStyle>,
    /// The display a new window opens on: `"current"` (where the window was
    /// when it closed; New Window, beside the window in front), `"mouse"`
    /// (the one under the pointer) or `"main"`.
    pub new_window_screen: Option<NewWindowScreen>,
    /// Global chord that shows and hides the quick terminal, such as
    /// `"ctrl+backquote"`; unset or `"none"` leaves it off.
    pub quick_terminal: Option<String>,
    /// The quick terminal's height as a fraction of the display's, 0.2 to
    /// 0.9; 0.4 when unset.
    pub quick_terminal_size: Option<f32>,
    /// The display edge the quick terminal drops from: `"top"` or `"bottom"`.
    pub quick_terminal_edge: Option<QuickTerminalEdge>,
    /// macOS: keep the quick terminal out of screen sharing, recordings and
    /// screenshots. On when unset.
    pub quick_terminal_private: Option<bool>,
    /// macOS: an icon in the menu bar with how many agents wait on you, and
    /// a menu of them and your sessions. Off when unset.
    pub menu_bar_icon: Option<bool>,
    /// Socket of the SSH agent `ssh://` hosts use, such as
    /// `"~/.1password/agent.sock"`: an app opened from the Dock does not
    /// see the shell's `SSH_AUTH_SOCK`.
    pub ssh_agent: Option<String>,
    /// Markdown renderer argv: UTF-8 Markdown on stdin, plain UTF-8 on stdout.
    /// `{width}` expands to columns. Unset uses bundled tmd; `[]` shows source.
    pub markdown_viewer: Option<Vec<String>>,
    /// The phux session whose ACP agent a tap of the right Command key
    /// prompts; `"chief"` when unset, `"none"` turns the tap off.
    pub chief: Option<String>,
    /// `false` drops the built-in chords: only `[rune.keys]` acts, plus the
    /// palette and Settings chords until you bind those commands.
    pub key_defaults: Option<bool>,
    /// `[rune.activity.<status>]`: what `blocked`, `failed`, `done` and
    /// `bell` do: `notify`, `badge`, `bounce` and `sound`.
    #[serde(skip_serializing_if = "ActivityCfg::is_empty")]
    pub activity: ActivityCfg,
    /// Milliseconds after the first key of a `[rune.keys]` sequence before
    /// a panel lists the keys that can follow; 400 when unset.
    pub which_key_delay_ms: Option<u64>,
    /// `[rune.keys]`: a chord such as `"cmd+shift+d"`, or a sequence such
    /// as `"ctrl+b>v"`, and the command it runs, or `"none"` to take a
    /// built-in chord away. `[rune.keys.modes.NAME]` holds a key mode.
    #[serde(skip_serializing_if = "RuneKeys::is_empty")]
    pub keys: RuneKeys,
}

/// `[rune] padding-color`: whether a program's background fills the
/// padding around the grid.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PaddingColor {
    /// Beside each row the program colored edge to edge, no cell a
    /// Powerline glyph: a full-screen program's ground, not a prompt's
    /// segment.
    #[default]
    Auto,
    /// Every edge cell's background, whatever it is.
    Always,
    /// The theme's background.
    Off,
}

/// `[rune] cursor-style`: the cursor's shape.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum CursorShape {
    /// Whatever the program asks for.
    #[default]
    Program,
    /// A block, whatever the program asks for.
    Block,
    /// A bar, whatever the program asks for.
    Bar,
    /// An underline, whatever the program asks for.
    Underline,
}

/// `[rune] cursor-blink`: a named speed, or a phase in milliseconds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(untagged)]
pub enum CursorBlink {
    /// `"program"`, `"off"`, `"slow"`, `"normal"` or `"fast"`.
    Speed(BlinkSpeed),
    /// Each phase, on or off, in milliseconds.
    Millis(u16),
}

/// A named cursor blink speed.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum BlinkSpeed {
    /// When the program asks, at Ghostty's 600 ms.
    #[default]
    Program,
    /// Never, even when the program asks.
    Off,
    /// When the program asks, at 900 ms.
    Slow,
    /// When the program asks, at 600 ms.
    Normal,
    /// When the program asks, at 350 ms.
    Fast,
}

/// `[rune] quick-terminal-edge`: where the quick terminal opens.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum QuickTerminalEdge {
    /// Across the top of the display.
    #[default]
    Top,
    /// Across the bottom of the display.
    Bottom,
}

/// `[rune] tab-bar`: where the terminal tabs go.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum TabBar {
    /// In the title bar while the sidebar is folded; while it shows, its
    /// rows are the tabs.
    #[default]
    Auto,
    /// In the title bar.
    Top,
    /// Under the panes.
    Bottom,
    /// Nowhere; the palette and shortcuts still switch tabs.
    Hidden,
}

/// `[rune] title-bar`: whether the band over the panes shows.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum TitleBar {
    /// Always.
    #[default]
    Shown,
    /// While the pointer is at the window's top edge.
    Hover,
    /// Never; a thin strip along the top still moves the window.
    Hidden,
}

/// `[rune] motion`: how the window's springs move.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum MotionStyle {
    /// The house springs.
    #[default]
    Natural,
    /// The same springs, a fifth quicker.
    Snappy,
    /// No motion: every change lands at once.
    Off,
}

/// `[rune] new-window-screen`: the display a new window opens on.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum NewWindowScreen {
    /// Where the window was when it closed, on a display still connected;
    /// New Window opens beside the window in front.
    #[default]
    Current,
    /// The display under the pointer.
    Mouse,
    /// The main display.
    Main,
}

/// `font-family` as written: one string or a list.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
enum Families {
    One(String),
    List(Vec<String>),
}

/// `font-family` as one string or a list, kept as one comma-separated string.
fn families<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Some(match Families::deserialize(d)? {
        Families::One(family) => family,
        Families::List(list) => list.join(", "),
    }))
}

impl RuneCfg {
    /// This table as a `[rune]` block to paste into `config.toml`.
    #[must_use]
    pub fn to_toml(&self) -> String {
        // Nested under `rune`, so its keys and modes come out as
        // `[rune.keys]` tables, never a bare `[keys]`.
        let text = toml::to_string(&std::collections::BTreeMap::from([("rune", self)]));
        let text = text.unwrap_or_default();
        if text.starts_with("[rune]") {
            text
        } else {
            format!("[rune]\n{text}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_round_trips_and_unset_keys_stay_out() {
        let cfg = RuneCfg {
            theme: Some("nord".into()),
            font_size: Some(14.0),
            copy_on_select: Some(true),
            ..RuneCfg::default()
        };
        let text = cfg.to_toml();
        assert_eq!(
            text,
            "[rune]\ntheme = \"nord\"\nfont-size = 14.0\ncopy-on-select = true\n"
        );
        let parsed = crate::loader::parse_client(&text, std::path::Path::new("config.toml"));
        assert_eq!(parsed.expect("parses").rune, cfg);
        let quick = "[rune]\nquick-terminal-size = 0.5\nquick-terminal-edge = \"bottom\"\n";
        let parsed = crate::loader::parse_client(quick, std::path::Path::new("config.toml"));
        let rune = parsed.expect("parses").rune;
        assert_eq!(rune.quick_terminal_size, Some(0.5));
        assert_eq!(rune.quick_terminal_edge, Some(QuickTerminalEdge::Bottom));
        let listed = "[rune]\nfont-family = [\"Berkeley Mono\", \"Symbols Nerd Font\"]\n";
        let parsed = crate::loader::parse_client(listed, std::path::Path::new("config.toml"));
        let family = parsed.expect("parses").rune.font_family;
        assert_eq!(family.as_deref(), Some("Berkeley Mono, Symbols Nerd Font"));
        let bars = "[rune]\ntab-bar = \"bottom\"\ntitle-bar = \"hidden\"\n";
        let rune = crate::loader::parse_client(bars, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!(
            (rune.tab_bar, rune.title_bar),
            (Some(TabBar::Bottom), Some(TitleBar::Hidden))
        );
        let look = "[rune]\nglass = 40\nsidebar-width = 300\n";
        let rune = crate::loader::parse_client(look, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!((rune.glass, rune.sidebar_width), (Some(40), Some(300.0)));
        let pointer = "[rune]\nsmooth-scroll = false\ntrackpad-gestures = false\n";
        let rune = crate::loader::parse_client(pointer, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!(
            (rune.smooth_scroll, rune.trackpad_gestures),
            (Some(false), Some(false))
        );
        let motion = "[rune]\nmotion = \"snappy\"\n";
        let motion = crate::loader::parse_client(motion, std::path::Path::new("config.toml"));
        assert_eq!(
            motion.expect("parses").rune.motion,
            Some(MotionStyle::Snappy)
        );
        let auto = "[rune]\ntab-bar = \"auto\"\n";
        let auto = crate::loader::parse_client(auto, std::path::Path::new("config.toml"));
        assert_eq!(auto.expect("parses").rune.tab_bar, Some(TabBar::Auto));
        let mac = "[rune]\nquick-terminal-private = false\nmenu-bar-icon = true\n";
        let rune = crate::loader::parse_client(mac, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!(
            (rune.quick_terminal_private, rune.menu_bar_icon),
            (Some(false), Some(true))
        );
        let sideways = "[rune]\nquick-terminal-edge = \"left\"\n";
        assert!(crate::loader::parse_client(sideways, std::path::Path::new("c.toml")).is_err());
    }

    #[test]
    fn keys_hold_chords_sequences_and_modes() {
        let keyed = "[rune.keys]\n\"cmd+d\" = \"none\"\n";
        let parsed = crate::loader::parse_client(keyed, std::path::Path::new("config.toml"));
        assert_eq!(parsed.expect("parses").rune.keys["cmd+d"], "none");
        let moded = "[rune]\nwhich-key-delay-ms = 250\n[rune.keys]\n\"ctrl+b>r\" = \"enter-mode:resize\"\n\
                     [rune.keys.modes.resize]\nleft = \"resize-left\"\n";
        let rune = crate::loader::parse_client(moded, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!(rune.which_key_delay_ms, Some(250));
        assert_eq!(rune.keys["ctrl+b>r"], "enter-mode:resize");
        assert_eq!(rune.keys.modes["resize"]["left"], "resize-left");
        assert!(!rune.keys.contains_key("modes"), "a mode is not a chord");
        let text = rune.to_toml();
        let again = crate::loader::parse_client(&text, std::path::Path::new("config.toml"));
        assert_eq!(again.expect("round trips").rune, rune, "{text}");
    }

    #[test]
    fn the_terminal_keys_parse_and_round_trip() {
        let terminal = "[rune]\nminimum-contrast = 3.0\npadding-color = \"always\"\n\
                        cursor-style = \"bar\"\ncursor-blink = \"fast\"\nline-height = 1.5\n\
                        font-weight = 300\nfont-features = [\"zero\", \"cv02 1\"]\n\
                        extended-palette = false\ndisplay-p3 = true\ncell-width = 0.05\n";
        let rune = crate::loader::parse_client(terminal, std::path::Path::new("config.toml"));
        let rune = rune.expect("parses").rune;
        assert_eq!(rune.minimum_contrast, Some(3.0));
        assert_eq!(rune.padding_color, Some(PaddingColor::Always));
        assert_eq!(rune.cursor_style, Some(CursorShape::Bar));
        assert_eq!(
            rune.cursor_blink,
            Some(CursorBlink::Speed(BlinkSpeed::Fast))
        );
        assert_eq!((rune.line_height, rune.cell_width), (Some(1.5), Some(0.05)));
        assert_eq!(rune.font_weight, Some(300));
        assert_eq!(rune.font_features.as_deref(), Some("zero, cv02 1"));
        assert_eq!(
            (rune.extended_palette, rune.display_p3),
            (Some(false), Some(true))
        );
        let millis = "[rune]\ncursor-blink = 450\n";
        let rune = crate::loader::parse_client(millis, std::path::Path::new("config.toml"));
        assert_eq!(
            rune.expect("parses").rune.cursor_blink,
            Some(CursorBlink::Millis(450))
        );
        let round = RuneCfg {
            cursor_blink: Some(CursorBlink::Millis(450)),
            padding_color: Some(PaddingColor::Off),
            ..RuneCfg::default()
        };
        let parsed = crate::loader::parse_client(&round.to_toml(), std::path::Path::new("c.toml"));
        assert_eq!(parsed.expect("parses").rune, round);
    }
}
