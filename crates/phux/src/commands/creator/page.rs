//! `phux creator page`: what holds the browser pages of the server.

use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

pub(super) fn run(runtime: &tokio::runtime::Runtime, socket: &Path) -> ExitCode {
    // It goes on when the pane that a page was opened from is closed. One that
    // a person started leads its group already, and ends with its terminal.
    let _ = rustix::process::setsid();
    match runtime.block_on(phux_page::run(socket, Rc::new(browser))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            error!("creator page: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The plugin that names this program (`plugins/browser`).
const PLUGIN: &str = "com.phux.browser";

/// What its table in the person's config may say.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// The browser, and arguments for it.
    command: Option<Vec<String>>,
}

/// What shows web pages here, read again for each page.
fn browser() -> Result<Vec<String>, String> {
    let read = phux_config::loader::load().map_err(|why| why.to_string());
    let command = read.and_then(|config| command_in(&config));
    command.map_err(|why| {
        // Whoever sees the tile reads the answer, and this names files.
        error!("config.toml: {why}");
        "the settings on this computer can't be read".to_owned()
    })
}

/// The plugin's own setting, or else the one from before it was a plugin.
fn command_in(config: &phux_config::Config) -> Result<Vec<String>, String> {
    let own = config.plugin_settings.get(PLUGIN).cloned();
    let own: Settings = own
        .unwrap_or_default()
        .try_into()
        .map_err(|why| format!("[plugin-settings.\"{PLUGIN}\"]: {why}"))?;
    let before = || config.defaults.browser.clone();
    Ok(own.command.or_else(before).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::command_in;

    #[test]
    fn the_plugins_setting_counts_before_the_older_one() {
        let read = |text: &str| {
            let path = std::path::Path::new("config.toml");
            let config = phux_config::parse_with_defaults(text, path);
            command_in(&config.map_err(|why| why.to_string())?)
        };
        let before = "[defaults]\nbrowser = [\"chrome\"]\n";
        let own = "[plugin-settings.\"com.phux.browser\"]\ncommand = [\"chromium\", \"--x\"]\n";
        assert_eq!(read(""), Ok(Vec::new()));
        assert_eq!(read(before), Ok(vec!["chrome".to_owned()]));
        let both = read(&format!("{before}{own}"));
        assert_eq!(both, Ok(vec!["chromium".to_owned(), "--x".to_owned()]));
        assert!(read(&own.replace("command", "comand")).is_err());
    }
}
