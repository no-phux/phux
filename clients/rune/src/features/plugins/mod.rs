//! What enabled plugins add to the window: palette actions and link
//! handlers, `[[sidebar]]` sections and `[[widgets]]` in the title bar.
//!
//! The contract is the terminal UI's (`phux_plugin::sidebar` and
//! `phux_plugin::widgets` hold the half both share): a section's rows are
//! this session's terminals rendered from its `format`, and an `exec`
//! widget is a separate process on the plugin's interval whose first line
//! is drawn as plain text. Every process runs off the window's thread.
//! Plugins run on Linux and macOS only; elsewhere the views draw nothing.

use rune::El;

use crate::desk::Desk;
use crate::ui::Tokens;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod actions;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod catalog;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod diagnostics;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod dialogue;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod discovery;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod health;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod legacy;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod presentation;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod prompt;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod recovery;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod retirement;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod surfaces;
pub(crate) mod ui;
mod view;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use actions::{Actions, Catalog, receive, worker};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use surfaces::Surfaces;

/// The plugin surfaces' seams: sections in the sidebar's band and widgets
/// in the title bar. Both draw nothing off Linux and macOS (`view`).
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn listen(&self, desk: &mut Desk, waker: &rune::Waker) {
        desk.plugins.health.recovery.listen(waker);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn before_poll(&self, desk: &mut Desk) -> bool {
        desk.plugins.health.recovery.poll()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn shutdown(&self, desk: &mut Desk) {
        desk.shutdown_plugin_owners();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn draws(&self, desk: &Desk, id: &phux_protocol::ids::ResourceId) -> Option<&'static str> {
        desk.plugin_presentation_retiring(id)
            .then_some("closing extension")
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn pane(&self, desk: &Desk, id: &phux_protocol::ids::ResourceId, t: &Tokens) -> Option<El> {
        retirement::pane(desk, id, t)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sheet_open(&self, desk: &Desk) -> bool {
        prompt::shown(desk) || desk.plugins.diagnostics_open
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sheet(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        prompt::sheet(desk, t).or_else(|| diagnostics::sheet(desk, t))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sheet_key(
        &self,
        desk: &mut Desk,
        event: &rune::KeyEvent,
        _: Option<crate::keys::Shortcut>,
        _: &mut rune::Tx,
    ) {
        if prompt::shown(desk) {
            prompt::key(desk, event);
        } else if event.key == rune::Key::Escape {
            diagnostics::close(desk);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn palette(&self, desk: &Desk) -> Vec<crate::palette::Item> {
        discovery::items(desk)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn palette_run(&self, desk: &mut Desk, id: &str, _: &mut rune::Tx) -> bool {
        discovery::run(desk, id)
    }

    fn sidebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        view::sidebar(desk, t)
    }

    fn titlebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        view::widgets(desk, t)
    }
}

/// The window's plugin state.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Default)]
pub(crate) struct Plugins {
    /// The palette's actions and the ⌘-click link handlers.
    pub(crate) actions: Actions,
    /// Sidebar sections and status widgets.
    pub(crate) surfaces: Surfaces,
    pub(crate) dialogue: Option<dialogue::Dialogue>,
    pub(crate) invocation: u64,
    /// Sink for an editor callback queued before its owning prompt retired.
    pub(crate) retired_edit: rune::TextEdit,
    pub(crate) diagnostics_open: bool,
    pub(crate) health: health::State,
    pub(crate) retiring: Vec<retirement::Retirement>,
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
