//! The settings window's state: what is remembered between launches and how
//! changing it reaches the runtime.

use phux_config_core::rune::{TabBar, TitleBar};
use phux_config_core::views::Density;
use phux_config_core::{ClientConfig, RuneCfg};
use rune::Tx;
use rune::prefs::Prefs;

use super::{Desk, NoticeKind};
use crate::grid;
use crate::theme::{self, Theme};

/// The interface sizes ⌘⌥+ and ⌘⌥− step through, in percent.
pub(crate) const INTERFACE_SIZES: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

/// A saved or configured interface size, held to 80–200%; 100% unset.
pub(super) fn interface_size(size: Option<u16>) -> u16 {
    size.map_or(100, |s| s.clamp(INTERFACE_SIZES[0], INTERFACE_SIZES[7]))
}

/// A saved, configured or zoomed text size, held to the grid's range;
/// the default unset.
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

mod bars;
mod category;
mod ergonomics;
mod labs;
mod levels;
mod look;
pub(super) mod pair;
mod pointer;
mod sidebar;
mod sidebar_edge;

pub(crate) use category::Category;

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
    /// Pair a phone: the code on screen and the devices that can connect.
    pub pairing: pair::Pairing,
    /// How far down a phone's category list is, as it reports.
    pub list_scroll: crate::desk::phone::navigation::Offset,
    /// Where the list goes back to once it is laid out again: where a
    /// level's back left it.
    restore_list: Option<f32>,
    /// When the page last closed, on the app clock.
    closed_at: Option<f64>,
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
    /// The chrome's size in percent (`INTERFACE_SIZES`): the view's zoom,
    /// which the terminal's text is held against.
    pub interface_size: u16,
    /// The terminal font family; empty is the default.
    pub font_family: String,
    /// The sidebar's width in points; `None` follows the window
    /// (`layout::sidebar_width`).
    pub sidebar_width: Option<f32>,
    pub notifications: bool,
    pub option_as_meta: bool,
    pub copy_on_select: bool,
    /// The wheel over a full-screen program sends arrows (DEC 1007 permitting).
    pub wheel_arrows: bool,
    /// A wheel's notches and the page keys ease through history.
    pub smooth_scroll: bool,
    /// Pinch to zoom a pane, and swipe the sidebar in and out.
    pub trackpad_gestures: bool,
    /// Ask before closing a terminal or tab with something running.
    pub confirm_close: bool,
    /// How much Liquid Glass shows through the window chrome, 0 to 100.
    pub glass: u8,
    /// The title bar: shown, revealed at the top edge, or gone.
    pub title_bar: TitleBar,
    /// Where the terminal tabs go.
    pub tab_bar: TabBar,
    /// The chrome's accent follows the one picked in System Settings.
    pub system_accent: bool,
    /// How tightly the chrome draws: lists' rows and panes' title rows.
    /// A sidebar view set compact (`[sidebar.views] density`) stays so.
    pub density: Density,
    /// The terminal text's OpenType features, one of `grid::FONT_FEATURES`.
    pub font_features: &'static str,
    /// Phone keyboard tools and session chrome, remembered per installation.
    pub pin_arrows: bool,
    pub accessory_symbols: bool,
    pub accessory_navigation: bool,
    pub session_actions: bool,
    pub session_indicators: bool,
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
            interface_size: interface_size(prefs.get("interface_size")),
            font_family: prefs.get("font_family").unwrap_or_default(),
            pin_arrows: prefs.get("pin_arrows").unwrap_or(true),
            accessory_symbols: prefs.get("accessory_symbols").unwrap_or(true),
            accessory_navigation: prefs.get("accessory_navigation").unwrap_or(true),
            session_actions: prefs.get("session_actions").unwrap_or(true),
            session_indicators: prefs.get("session_indicators").unwrap_or(true),
            square_phone_corners: prefs.get("square_phone_corners").unwrap_or(false),
            // The sidebar's dragged edge (`sidebar_edge`).
            sidebar_width: prefs.get(sidebar_edge::PREF),
            notifications: prefs.get("notifications").unwrap_or(true),
            option_as_meta: prefs.get("option_as_meta").unwrap_or(false),
            copy_on_select: prefs.get("copy_on_select").unwrap_or(false),
            wheel_arrows: prefs.get("wheel_arrows").unwrap_or(true),
            smooth_scroll: prefs.get("smooth_scroll").unwrap_or(true),
            trackpad_gestures: prefs.get("trackpad_gestures").unwrap_or(true),
            confirm_close: prefs.get("confirm_close").unwrap_or(false),
            glass: prefs.get::<u8>("glass").unwrap_or(0).min(100),
            title_bar: bars::saved(prefs),
            tab_bar: TabBar::Auto,
            system_accent: prefs.get("system_accent").unwrap_or(false),
            density: prefs.get("density").unwrap_or_default(),
            font_features: grid::font_features(
                &prefs.get::<String>("font_features").unwrap_or_default(),
            ),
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
            interface_size: (file.interface_size)
                .map_or(self.interface_size, |s| interface_size(Some(s))),
            font_family: file.font_family.clone().unwrap_or(self.font_family),
            sidebar_width: file.sidebar_width.or(self.sidebar_width),
            notifications: file.notifications.unwrap_or(self.notifications),
            option_as_meta: file.option_as_meta.unwrap_or(self.option_as_meta),
            copy_on_select: file.copy_on_select.unwrap_or(self.copy_on_select),
            wheel_arrows: file.wheel_arrows.unwrap_or(self.wheel_arrows),
            smooth_scroll: file.smooth_scroll.unwrap_or(self.smooth_scroll),
            trackpad_gestures: file.trackpad_gestures.unwrap_or(self.trackpad_gestures),
            confirm_close: file.confirm_close.unwrap_or(self.confirm_close),
            glass: file.glass.map_or(self.glass, |g| g.min(100)),
            title_bar: file.title_bar.unwrap_or(self.title_bar),
            tab_bar: file.tab_bar.unwrap_or(self.tab_bar),
            system_accent: file.system_accent.unwrap_or(self.system_accent),
            density: self.density,
            pin_arrows: self.pin_arrows,
            accessory_symbols: self.accessory_symbols,
            accessory_navigation: self.accessory_navigation,
            session_actions: self.session_actions,
            session_indicators: self.session_indicators,
            square_phone_corners: self.square_phone_corners,
            font_features: self.font_features,
        }
    }
}

/// `config.toml` as a client reads it, and what was wrong with the file if
/// it did not load; its `[[sessions]]` colours and `[[icons]]` are learned on
/// the way. Tests
/// never read the real file.
pub(super) fn load_file() -> (ClientConfig, Option<String>) {
    if cfg!(test) {
        return (ClientConfig::default(), None);
    }
    match phux_config_core::loader::load_client() {
        Ok(mut config) => {
            crate::session_color::learn(std::mem::take(&mut config.sessions));
            phux_config_core::pane_icon::learn(std::mem::take(&mut config.icons));
            if let Some(socket) = config.rune.ssh_agent.as_deref().map(str::trim) {
                let home = std::env::var_os("HOME").unwrap_or_default();
                let socket = socket.strip_prefix("~/").map_or_else(
                    || socket.into(),
                    |rest| std::path::Path::new(&home).join(rest),
                );
                phux_client_runtime::connection::set_ssh_agent(socket);
            }
            (config, None)
        }
        Err(err) => (ClientConfig::default(), Some(err.to_string())),
    }
}

impl Desk {
    /// True, with a word on why, when `config.toml` owns a setting.
    pub(super) fn file_managed(&mut self, set: bool) -> bool {
        if set {
            self.say(
                NoticeKind::Info,
                "Set in config.toml. Edit the file to change it.",
            );
        }
        set
    }

    /// What is chosen now, as a `[rune]` block for `config.toml`.
    pub fn copy_config(&mut self, tx: &mut Tx) {
        tx.copy(self.config_table().to_toml());
        self.say(NoticeKind::Info, "Copied settings as a [rune] table.");
    }

    /// The `[rune]` table `copy_config` writes. A key newer builds added
    /// is written only when it isn't its default, so the table still
    /// loads in an older phux, whose `[rune]` refuses keys it doesn't know.
    pub(super) fn config_table(&self) -> RuneCfg {
        let settings = &self.settings;
        RuneCfg {
            theme: Some(settings.theme.map_or(String::new(), |t| t.id.to_owned())),
            font_size: Some(settings.font_size),
            interface_size: Some(settings.interface_size),
            font_family: Some(settings.font_family.clone()),
            glass: Some(settings.glass),
            sidebar_width: settings.sidebar_width,
            notifications: Some(settings.notifications),
            option_as_meta: Some(settings.option_as_meta),
            copy_on_select: Some(settings.copy_on_select),
            wheel_arrows: Some(settings.wheel_arrows),
            smooth_scroll: (!settings.smooth_scroll).then_some(false),
            trackpad_gestures: (!settings.trackpad_gestures).then_some(false),
            confirm_close: Some(settings.confirm_close),
            tab_bar: Some(settings.tab_bar),
            title_bar: Some(settings.title_bar),
            system_accent: settings.system_accent.then_some(true),
            ..RuneCfg::default()
        }
    }

    /// Set the interface size; `None` is 100%. Like `zoom`, a file's
    /// `interface-size` is only where a window starts.
    pub fn set_interface_size(&mut self, size: Option<u16>) {
        self.settings.interface_size = interface_size(size);
        let _ = self
            .prefs
            .set("interface_size", &self.settings.interface_size);
    }

    /// Move `steps` along `INTERFACE_SIZES` from the current size.
    pub fn step_interface_size(&mut self, steps: i32) {
        let mut size = self.settings.interface_size;
        for _ in 0..steps.unsigned_abs() {
            let next = if steps > 0 {
                INTERFACE_SIZES.iter().find(|&&s| s > size)
            } else {
                INTERFACE_SIZES.iter().rev().find(|&&s| s < size)
            };
            size = next.copied().unwrap_or(size);
        }
        self.set_interface_size(Some(size));
    }

    // A file's `font-size` is where each window starts; zooming still works.
    pub fn zoom(&mut self, size: Option<f32>) {
        self.settings.font_size = font_size(size);
        let _ = self.prefs.set("font_size", &self.settings.font_size);
        self.connection.fitted.clear();
        self.fit();
    }

    /// Step to the next family in `grid::FONT_CHOICES`; one from prefs
    /// that isn't listed steps to the default.
    pub fn next_font(&mut self) {
        if self.file_managed(self.file.font_family.is_some()) {
            return;
        }
        let at = grid::FONT_CHOICES
            .iter()
            .position(|f| *f == self.settings.font_family);
        let next = at.map_or(0, |i| (i + 1) % grid::FONT_CHOICES.len());
        grid::FONT_CHOICES[next].clone_into(&mut self.settings.font_family);
        let _ = self.prefs.set("font_family", &self.settings.font_family);
        self.font.due = true;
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
        self.theme()
            .map_or_else(|| Theme::system_terminal(dark), Theme::terminal)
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

    /// Omarchy changed its theme: a window following it repaints.
    /// Omarchy's theme, Pair a phone's answers and the end of a closed
    /// page's exit. True when any changed what is on screen.
    pub(super) fn pump_settings(&mut self, tx: &mut Tx) -> bool {
        self.follow_omarchy() | self.pump_pairing(tx) | self.settle_settings(tx)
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

    /// Glass behind the chrome, 0 (solid) to 100 percent, applied live.
    pub fn set_glass(&mut self, percent: u8) {
        if self.file_managed(self.file.glass.is_some()) {
            return;
        }
        self.settings.glass = percent.min(100);
        let _ = self.prefs.set("glass", &self.settings.glass);
    }

    /// The glass fraction to draw: macOS only, where the window is
    /// transparent and the system draws Liquid Glass behind it.
    pub fn glass(&self) -> f32 {
        if cfg!(target_os = "macos") {
            f32::from(self.settings.glass) / 100.0
        } else {
            0.0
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

    pub fn toggle_notifications(&mut self) {
        if self.file_managed(self.file.notifications.is_some()) {
            return;
        }
        self.settings.notifications = !self.settings.notifications;
        let _ = self
            .prefs
            .set("notifications", &self.settings.notifications);
    }

    pub fn toggle_option_as_meta(&mut self) {
        if self.file_managed(self.file.option_as_meta.is_some()) {
            return;
        }
        self.settings.option_as_meta = !self.settings.option_as_meta;
        let _ = self
            .prefs
            .set("option_as_meta", &self.settings.option_as_meta);
    }

    pub fn toggle_copy_on_select(&mut self) {
        if self.file_managed(self.file.copy_on_select.is_some()) {
            return;
        }
        self.settings.copy_on_select = !self.settings.copy_on_select;
        let _ = self
            .prefs
            .set("copy_on_select", &self.settings.copy_on_select);
    }

    pub fn toggle_confirm_close(&mut self) {
        if self.file_managed(self.file.confirm_close.is_some()) {
            return;
        }
        self.settings.confirm_close = !self.settings.confirm_close;
        let _ = self
            .prefs
            .set("confirm_close", &self.settings.confirm_close);
    }

    pub fn toggle_system_accent(&mut self) {
        if self.file_managed(self.file.system_accent.is_some()) {
            return;
        }
        self.settings.system_accent = !self.settings.system_accent;
        let _ = self
            .prefs
            .set("system_accent", &self.settings.system_accent);
    }

    /// Selection finished: hand it to the clipboard when asked to.
    pub fn selection_done(&mut self, tx: &mut Tx) {
        if self.settings.copy_on_select {
            self.copy(tx);
        }
    }
}

mod search;

#[cfg(test)]
mod tests;
