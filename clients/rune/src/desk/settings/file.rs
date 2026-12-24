//! `config.toml` and Settings: reading the file, the rows it owns, and
//! what is chosen now written back as a `[rune]` table.

use phux_config_core::rune::MotionStyle;
use phux_config_core::{ClientConfig, RuneCfg};
use rune::Tx;

use crate::desk::{Desk, Ground, NoticeKind};

/// `config.toml` as a client reads it, and what was wrong with the file if
/// it did not load; its `[[sessions]]` colours and `[[icons]]` are learned on
/// the way. Tests
/// never read the real file.
pub(in crate::desk) fn load_file() -> (ClientConfig, Option<String>) {
    if cfg!(test) {
        // Answers send at once unless a test holds them (`desk::inbox::hold`).
        let mut config = ClientConfig::default();
        config.rune.answer_hold_ms = Some(0);
        return (config, None);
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
    pub(in crate::desk) fn file_managed(&mut self, set: bool) -> bool {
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
    pub(crate) fn config_table(&self) -> RuneCfg {
        let settings = &self.settings;
        let mut table = RuneCfg {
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
            motion: (settings.motion != MotionStyle::Natural).then_some(settings.motion),
            font_features: (!settings.font_features.is_empty())
                .then(|| settings.font_features.to_owned()),
            ..RuneCfg::default()
        };
        settings.terminal.table(&mut table);
        settings.mac.table(&mut table);
        settings.chrome.table(&mut table);
        table.ground = (settings.ground != Ground::Flat).then(|| settings.ground.into());
        table.ground_image =
            (!settings.ground_image.is_empty()).then(|| settings.ground_image.clone());
        table
    }
}
