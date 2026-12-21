//! `[rune]`: the desktop app's settings, for people who keep them in a file.

use serde::{Deserialize, Serialize};

mod activity;
mod keys;
pub use activity::{ActivityCfg, ActivityChannels, ActivitySound};
pub use keys::RuneKeys;

/// `[rune]` table: settings the desktop app otherwise keeps in its own prefs.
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
    /// Which Option keys send Meta (Esc-prefixed) instead of composing
    /// characters: `"off"`, `"both"`, `"left"` or `"right"`. `true` is
    /// `"both"` and `false` is `"off"`. Off when unset.
    #[serde(deserialize_with = "option_keys")]
    #[schemars(with = "Option<OptionKeys>")]
    pub option_as_meta: Option<OptionAsMeta>,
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
    /// What the sidebar and title bar sit on: `"flat"` (the theme's colour,
    /// the default), `"gradient"` or `"image"` (the picture `ground-image`
    /// names).
    pub ground: Option<GroundStyle>,
    /// The picture the `"image"` ground draws, scaled to cover the window:
    /// a path to a PNG, JPEG, WebP or GIF; `~/` is your home folder.
    pub ground_image: Option<String>,
    /// The corner of the panes where toasts, an agent's question and update
    /// notices stack: `"bottom-left"`, `"bottom-right"` (the default),
    /// `"top-left"` or `"top-right"`.
    pub notifications_corner: Option<NoticeCorner>,
    /// With the sidebar folded, a pointer resting on the window's left edge
    /// brings it out over the panes. On when unset.
    pub sidebar_hover_peek: Option<bool>,
    /// A pointer resting on a tab shows a card of what runs in it. On when
    /// unset.
    pub tab_previews: Option<bool>,
    /// With the sidebar folded, the title bar stays shown with the tabs in
    /// it, even with `title-bar = "hover"`. On when unset.
    pub folded_tabs_shown: Option<bool>,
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
    /// A bar or underline cursor's thickness in points, 0.5 to 4. Unset,
    /// it is two of the display's pixels.
    pub cursor_thickness: Option<f32>,
    /// Round the cursor's corners. Off when unset.
    pub cursor_rounded: Option<bool>,
    /// The cursor glides to where it moves instead of jumping; Reduce
    /// Motion keeps it jumping. Off when unset.
    pub cursor_smooth: Option<bool>,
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
    /// macOS: hold the keyboard away from other apps while you type at a
    /// password prompt (`sudo`, `ssh`) in the pane in front. On when unset.
    pub secure_input: Option<bool>,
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
    /// Milliseconds an answer from the Inbox or a question card waits in the
    /// app, with Undo (Esc on a desktop), before it is sent; 0 sends at
    /// once. 1500 when unset, at most 10000.
    pub answer_hold_ms: Option<u64>,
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

/// `[rune] ground`: what the window's chrome sits on.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum GroundStyle {
    /// The theme's ground colour, edge to edge.
    #[default]
    Flat,
    /// The theme's ground leaning toward its accent across the window.
    Gradient,
    /// A picture under a veil of the theme's ground.
    Image,
}

/// `[rune] notifications-corner`: where the notification stack sits.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum NoticeCorner {
    /// The foot of the panes, on the left.
    BottomLeft,
    /// The foot of the panes, on the right.
    #[default]
    BottomRight,
    /// The top of the panes, on the left.
    TopLeft,
    /// The top of the panes, on the right.
    TopRight,
}

impl NoticeCorner {
    /// Every corner, in the order Settings lists them.
    pub const ALL: [Self; 4] = [
        Self::BottomLeft,
        Self::BottomRight,
        Self::TopLeft,
        Self::TopRight,
    ];

    /// The id the corner is written and saved by.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
        }
    }

    /// Whether the stack hangs from the top of the panes.
    #[must_use]
    pub const fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    /// Whether the stack keeps to the right.
    #[must_use]
    pub const fn right(self) -> bool {
        matches!(self, Self::BottomRight | Self::TopRight)
    }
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

/// `[rune] option-as-meta`: which Option keys send Meta.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum OptionAsMeta {
    /// Both Option keys compose the layout's characters (å, ∑).
    #[default]
    Off,
    /// Both Option keys send Meta.
    Both,
    /// The left Option key sends Meta; the right one composes.
    Left,
    /// The right Option key sends Meta; the left one composes.
    Right,
}

impl From<bool> for OptionAsMeta {
    fn from(on: bool) -> Self {
        if on { Self::Both } else { Self::Off }
    }
}

impl OptionAsMeta {
    /// Every choice, in the order Settings lists them.
    pub const ALL: [Self; 4] = [Self::Off, Self::Both, Self::Left, Self::Right];

    /// Whether an Option chord sends Meta, given which Option keys are down.
    #[must_use]
    pub const fn sends_meta(self, left: bool, right: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Both => true,
            Self::Left => left,
            Self::Right => right,
        }
    }
}

/// `option-as-meta` as written: a choice, or the switch it used to be.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
enum OptionKeys {
    Switch(bool),
    Keys(OptionAsMeta),
}

fn option_keys<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<OptionAsMeta>, D::Error> {
    Ok(Some(match OptionKeys::deserialize(d)? {
        OptionKeys::Switch(on) => on.into(),
        OptionKeys::Keys(keys) => keys,
    }))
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
mod tests;
