//! Rex-compatible Lua in the window (`[lua] init`, docs/lua.md).
//!
//! The file runs on a `phux_lua` worker thread, so an action that waits on
//! a command or a question never holds the window. What it declares comes
//! back as `Loaded`: its actions become palette rows and its keys bind in
//! the window's keymap under the plugin id `PLUGIN`, where `[rune.keys]`
//! still wins. What only the window can do (split, focus, the palette)
//! comes back as a request the window answers, and `rex.ui.pick` and
//! `rex.ui.input` open the window's own picker sheet.
//!
//! Lua runs on Linux and macOS only; elsewhere the feature is absent.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod host;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod ops;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod prompt;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod state;
#[cfg(test)]
mod tests;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use state::Lua;

/// The window's Lua state: nothing off Linux and macOS.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[derive(Debug, Default)]
pub(crate) struct Lua;

/// The plugin id the keymap files Lua's keys under.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) const PLUGIN: &str = "lua";

/// The Lua seams: the worker's lifecycle, its keys, its palette rows, and
/// its questions as a sheet.
pub(crate) struct Hooks;

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl crate::features::Feature for Hooks {
    fn listen(&self, desk: &mut crate::desk::Desk, waker: &rune::Waker) {
        state::listen(desk, waker);
    }

    fn before_poll(&self, desk: &mut crate::desk::Desk) -> bool {
        state::before_poll(desk)
    }

    fn poll(&self, desk: &mut crate::desk::Desk, _clock: f64, tx: &mut rune::Tx) -> bool {
        ops::poll(desk, tx)
    }

    fn keys(&self, desk: &crate::desk::Desk, keys: &mut crate::keys::Keymap) {
        state::keys(desk, keys);
    }

    fn bound(&self, desk: &mut crate::desk::Desk, plugin: &str, id: &str) -> bool {
        plugin == PLUGIN && state::press(desk, id)
    }

    fn sheet_open(&self, desk: &crate::desk::Desk) -> bool {
        prompt::shown(desk)
    }

    fn sheet(&self, desk: &crate::desk::Desk, t: &crate::ui::Tokens) -> Option<rune::El> {
        prompt::sheet(desk, t)
    }

    fn sheet_key(
        &self,
        desk: &mut crate::desk::Desk,
        event: &rune::KeyEvent,
        _: Option<crate::keys::Shortcut>,
        _: &mut rune::Tx,
    ) {
        prompt::key(desk, event);
    }

    fn palette(&self, desk: &crate::desk::Desk) -> Vec<crate::palette::Item> {
        state::palette(desk)
    }

    fn palette_run(&self, desk: &mut crate::desk::Desk, id: &str, _: &mut rune::Tx) -> bool {
        state::palette_run(desk, id)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl crate::features::Feature for Hooks {}
