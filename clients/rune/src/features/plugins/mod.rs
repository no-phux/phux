//! What enabled plugins add to the window: palette actions and link
//! handlers, `[[sidebar]]` sections and `[[widgets]]` in the title bar.
//!
//! The contract is the terminal UI's (`phux_plugin::sidebar` and
//! `phux_plugin::widgets` hold the half both share): a section's rows are
//! this session's terminals rendered from its `format`, and an `exec`
//! widget is a separate process on the plugin's interval whose first line
//! is drawn as plain text. Every process runs off the window's thread.
//! Plugins run on Linux and macOS only; elsewhere the views draw nothing.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod actions;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod presentation;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod surfaces;
mod view;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use actions::{Actions, Catalog, receive, worker};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use surfaces::Surfaces;
pub(crate) use view::{sidebar, widgets};

/// The window's plugin state.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Default)]
pub(crate) struct Plugins {
    /// The palette's actions and the ⌘-click link handlers.
    pub(crate) actions: Actions,
    /// Sidebar sections and status widgets.
    pub(crate) surfaces: Surfaces,
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
