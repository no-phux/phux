//! The settings window's state: what is remembered between launches and how
//! changing it reaches the runtime.

use phux_config_core::RuneCfg;
use phux_config_core::rune::{MotionStyle, OptionAsMeta};
use phux_config_core::views::Density;
use rune::Tx;
use rune::prefs::Prefs;

use super::Desk;
use crate::grid;
use crate::prefs_value;
use crate::theme::{self, Theme};

/// The chosen font family's way onto the panes: due behind Rune's mono
/// slot, then fitted once Rune measures in it.
#[derive(Debug)]
pub(super) struct FontFit {
    /// `settings.font_family` is not behind Rune's mono slot yet.
    due: bool,
    /// `rune::text::font_epoch` when the panes were last fitted.
    epoch: u64,
}

impl FontFit {
    pub(super) fn new(due: bool) -> Self {
        Self {
            due,
            epoch: rune::text::font_epoch(),
        }
    }
}

pub(super) fn font_size(size: Option<f32>) -> f32 {
    size.map_or(grid::DEFAULT_FONT_SIZE, |s| {
        s.clamp(grid::MIN_FONT_SIZE, grid::MAX_FONT_SIZE)
    })
}

mod category;
mod ergonomics;
pub(crate) use ergonomics::PhoneStyle;
mod file;
mod labs;
mod levels;
mod look;
mod pointer;
mod switches;
mod terminal;

pub(crate) use category::Category;
pub(super) use file::load_file;
pub(crate) use terminal::{CURSOR_THICKNESSES, FONT_WEIGHTS, Terminal};

#[derive(Default, Debug)]
pub struct SettingsUi {
    pub category: Option<Category>,
    pub query: rune::TextEdit,
    /// The existing theme palette returns here on both accept and cancel.
    pub return_from_themes: bool,
    /// Settings came back from the theme palette, so its theme row takes
    /// the keyboard back as it opens. Rune carries a replaced modal's own
    /// return target forward (as `dialog.close(); next.showModal()` does),
    /// not the row the palette was opened from.
    pub back_from_themes: bool,
    /// How far down a phone's category list is, as it reports.
    pub list_scroll: crate::desk::phone::navigation::Offset,
    /// Where the list goes back to once it is laid out again: where a
    /// level's back left it.
    restore_list: Option<f32>,
    /// When the page last closed, on the app clock.
    closed_at: Option<f64>,
    /// The choice row whose in-app picker is open, where the platform has
    /// no native pop-up menu (`rune::popup_menu_supported`).
    pub choice_menu: Option<&'static str>,
}

/// What the person chose, as stored: each saved choice with
/// `config.toml`'s `[rune]` keys laid over it ([`Settings::over`]), the one
/// place a file beats a saved preference.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is a separate stored toggle"
)]
pub struct Settings {
    pub theme: Option<&'static Theme>,
    /// Terminal text size in points; zooming changes it.
    pub font_size: f32,
    /// The terminal font family; empty is the default.
    pub font_family: String,
    pub notifications: bool,
    /// Post alerts even when the pane is on screen in the focused window.
    pub alert_focused: bool,
    /// Which Option keys send Meta instead of composing characters.
    pub option_as_meta: OptionAsMeta,
    /// The wheel over a full-screen program sends arrows (DEC 1007 permitting).
    pub wheel_arrows: bool,
    /// A wheel's notches and the page keys ease through history.
    pub smooth_scroll: bool,
    /// Ask before closing a terminal or tab with something running.
    pub confirm_close: bool,
    /// How much Liquid Glass shows through the window chrome, 0 to 100.
    pub glass: u8,
    /// The chrome's accent follows the one picked in System Settings.
    pub system_accent: bool,
    /// How tightly the chrome draws: lists' rows and panes' title rows.
    /// A sidebar view set compact (`[sidebar.views] density`) stays so.
    pub density: Density,
    /// How the springs move, beside the system's Reduce Motion.
    pub motion: MotionStyle,
    /// The terminal text's OpenType features: one of `grid::FONT_FEATURES`,
    /// or `[rune] font-features`.
    pub font_features: &'static str,
    /// Contrast, padding, palette, cursor and typography of the cells.
    pub terminal: Terminal,
    /// Phone keyboard tools and session chrome, remembered per installation.
    pub pin_arrows: bool,
    pub accessory_symbols: bool,
    pub accessory_navigation: bool,
    /// Whether session New pane and Close stay visible at rest (desktop
    /// default off: revealed on hover; phones default on). An explicit saved
    /// choice always wins; see `Desk::session_actions`.
    pub session_actions: Option<bool>,
    pub session_indicators: bool,
    pub(crate) phone_style: PhoneStyle,
    pub square_phone_corners: bool,
}

impl Settings {
    pub fn load(prefs: &Prefs) -> Self {
        Self {
            // Never chosen: Omarchy's theme where there is one. An empty id
            // is System, picked on purpose.
            theme: prefs
                .get::<String>("theme")
                .map_or_else(theme::omarchy, |id| theme::find(&id)),
            font_size: font_size(prefs.get("font_size")),
            font_family: prefs.get("font_family").unwrap_or_default(),
            pin_arrows: prefs.get("pin_arrows").unwrap_or(true),
            accessory_symbols: prefs.get("accessory_symbols").unwrap_or(true),
            accessory_navigation: prefs.get("accessory_navigation").unwrap_or(true),
            session_actions: prefs.get("session_actions"),
            session_indicators: prefs.get("session_indicators").unwrap_or(true),
            phone_style: PhoneStyle::from_id(
                &prefs.get::<String>("phone_style").unwrap_or_default(),
            ),
            square_phone_corners: prefs.get("square_phone_corners").unwrap_or(false),
            notifications: prefs.get("notifications").unwrap_or(true),
            alert_focused: prefs.get("alert_focused").unwrap_or(false),
            // A choice since it was a switch: a saved `true` is Both.
            option_as_meta: (prefs_value::get::<OptionAsMeta>(prefs, "option_as_meta"))
                .or_else(|| prefs.get::<bool>("option_as_meta").map(OptionAsMeta::from))
                .unwrap_or_default(),
            wheel_arrows: prefs.get("wheel_arrows").unwrap_or(true),
            smooth_scroll: prefs.get("smooth_scroll").unwrap_or(true),
            confirm_close: prefs.get("confirm_close").unwrap_or(false),
            glass: prefs.get::<u8>("glass").unwrap_or(0).min(100),
            system_accent: prefs.get("system_accent").unwrap_or(false),
            density: prefs_value::get::<Density>(prefs, "density").unwrap_or_default(),
            motion: prefs_value::get::<MotionStyle>(prefs, "motion").unwrap_or_default(),
            font_features: grid::font_features(
                &prefs.get::<String>("font_features").unwrap_or_default(),
            ),
            terminal: Terminal::load(prefs),
        }
    }

    /// These settings with `config.toml`'s `[rune]` keys laid over them,
    /// held to the same ranges a saved choice is.
    pub fn over(self, file: &RuneCfg) -> Self {
        Self {
            theme: file
                .theme
                .as_deref()
                .map_or(self.theme, |id| theme::find(id)),
            font_size: file
                .font_size
                .map_or(self.font_size, |s| font_size(Some(s))),
            font_family: file.font_family.clone().unwrap_or(self.font_family),
            notifications: file.notifications.unwrap_or(self.notifications),
            alert_focused: self.alert_focused,
            option_as_meta: file.option_as_meta.unwrap_or(self.option_as_meta),
            wheel_arrows: file.wheel_arrows.unwrap_or(self.wheel_arrows),
            smooth_scroll: file.smooth_scroll.unwrap_or(self.smooth_scroll),
            confirm_close: file.confirm_close.unwrap_or(self.confirm_close),
            glass: file.glass.map_or(self.glass, |g| g.min(100)),
            system_accent: file.system_accent.unwrap_or(self.system_accent),
            density: self.density,
            motion: file.motion.unwrap_or(self.motion),
            pin_arrows: self.pin_arrows,
            accessory_symbols: self.accessory_symbols,
            accessory_navigation: self.accessory_navigation,
            session_actions: self.session_actions,
            session_indicators: self.session_indicators,
            phone_style: self.phone_style,
            square_phone_corners: self.square_phone_corners,
            font_features: (file.font_features.as_deref())
                .map_or(self.font_features, grid::font_features),
            terminal: self.terminal.over(file),
        }
    }

    /// Apply `[notifications]` keys that carry over from `config.toml`.
    pub const fn over_notifications(
        mut self,
        notifications: phux_config_core::ClientNotifications,
    ) -> Self {
        if let Some(suppress) = notifications.suppress_focused {
            self.alert_focused = !suppress;
        }
        self
    }
}

impl Desk {
    // A file's `font-size` is where each window starts; zooming still works.
    pub fn zoom(&mut self, size: Option<f32>) {
        self.settings.font_size = font_size(size);
        let _ = self.prefs.set("font_size", &self.settings.font_size);
        self.connection.fitted.clear();
        self.fit();
    }

    /// Put a chosen family behind the mono slot, then refit the panes once
    /// Rune measures in it (the frame after).
    pub(super) fn follow_font(&mut self, tx: &mut Tx) {
        if std::mem::take(&mut self.font.due) {
            tx.set_font_families(
                grid::FAMILIES.0,
                grid::mono_family(&self.settings.font_family),
            );
            tx.wake_after(std::time::Duration::ZERO);
        }
        let epoch = rune::text::font_epoch();
        if std::mem::replace(&mut self.font.epoch, epoch) != epoch {
            self.fit();
        }
    }

    pub fn settings_themes(&mut self) {
        self.open_themes();
        self.settings_ui.return_from_themes = true;
    }

    /// Install the chosen palette on the runtime. Live panes repaint with it.
    pub(super) fn apply_theme(&mut self) {
        self.install_terminal_theme();
        self.generation += 1;
    }

    fn install_terminal_theme(&self) {
        self.worn.set(self.theme());
        if let Some(client) = &self.connection.client {
            let theme = self.terminal_theme();
            client.with_control(|control| control.set_terminal_theme(Some(theme)));
        }
    }

    pub(crate) fn terminal_theme(&self) -> phux_client_runtime::engine::TerminalTheme {
        let dark = self.system_dark.get().unwrap_or(true);
        let theme = self
            .theme()
            .map_or_else(|| Theme::system_terminal(dark), Theme::terminal);
        phux_client_runtime::engine::TerminalTheme {
            extended: self.settings.terminal.extended_palette,
            ..theme
        }
    }

    /// The theme this window wears: the viewed machine's own, a satellite's
    /// while its terminal shows, else the one chosen.
    pub fn theme(&self) -> Option<&'static Theme> {
        let shown = self.connection.shown.as_ref();
        let satellite = shown.and_then(|s| s.resource.host());
        let host = satellite.map_or_else(|| self.machines.label(), |h| h.as_str());
        crate::host_color::theme(host).or(self.settings.theme)
    }

    /// The window moved to or from a machine with its own theme: wear it.
    pub(super) fn follow_host_theme(&mut self) -> bool {
        if self.worn.get() == self.theme() {
            return false;
        }
        self.apply_theme();
        true
    }

    /// The view saw the system appearance: with no theme picked, the
    /// terminal follows a change to it.
    pub fn follow_appearance(&self, dark: bool) {
        if self.system_dark.replace(Some(dark)) != Some(dark) && self.theme().is_none() {
            self.install_terminal_theme();
        }
    }

    /// Omarchy's theme and the end of a closed page's exit. True when any changed what is on screen.
    pub(super) fn pump_settings(&mut self, tx: &mut Tx) -> bool {
        self.follow_omarchy() | self.follow_theme_file() | self.settle_settings(tx)
    }

    fn follow_omarchy(&mut self) -> bool {
        let Some(shown) = self.settings.theme.filter(|t| t.id == "omarchy") else {
            return false;
        };
        let Some(fresh) = theme::omarchy().filter(|fresh| !std::ptr::eq(*fresh, shown)) else {
            return false;
        };
        self.settings.theme = Some(fresh);
        self.apply_theme();
        true
    }

    /// A theme file was saved: a window showing that theme repaints with
    /// what the file says now. A file that stops reading keeps its last
    /// colours, so a half-typed save never drops the theme.
    fn follow_theme_file(&mut self) -> bool {
        let Some(shown) = self.settings.theme.filter(|t| t.id.starts_with("file:")) else {
            return false;
        };
        let Some(fresh) = theme::find(shown.id).filter(|fresh| *fresh != shown) else {
            return false;
        };
        self.settings.theme = Some(fresh);
        self.apply_theme();
        true
    }

    /// Auto (`None`) follows the system with no theme; Light or Dark keeps
    /// the current theme when it is already that, else takes the first one
    /// that is, in the picker's order.
    pub fn choose_scheme(&mut self, dark: Option<bool>) {
        let Some(dark) = dark else {
            return self.choose_theme(None);
        };
        if self.settings.theme.is_some_and(|t| t.dark == dark) {
            return;
        }
        if let Some(theme) = crate::theme::all().find(|t| t.dark == dark) {
            self.choose_theme(Some(theme));
        }
    }

    pub fn choose_theme(&mut self, theme: Option<&'static Theme>) {
        if self.file_managed(self.file.theme.is_some()) {
            return;
        }
        self.settings.theme = theme;
        let _ = self
            .prefs
            .set("theme", &theme.map_or(String::new(), |t| t.id.to_owned()));
        self.apply_theme();
    }
}

mod search;

#[cfg(test)]
mod tests;
