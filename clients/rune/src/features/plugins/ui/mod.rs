//! A plugin's own UI in the window: the `[ui]` scripts of enabled plugins,
//! each in a confined `PsychoScript` VM, drawing sidebar sections, title bar
//! items and palette commands ([`PLUGIN_UI.md`](../../../../PLUGIN_UI.md)).
//!
//! Desktop only, and only in a build with the `plugin-ui` feature while
//! `[labs] plugin-ui` is on; everywhere else these seams answer as if the
//! feature did not exist, and the engine is not in the binary (the phone's
//! App Store terms forbid downloaded code that changes the app).

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn health_observation(desk: &crate::desk::Desk) -> super::health::UiObservation {
    #[cfg(feature = "plugin-ui")]
    {
        on::health::observation(desk)
    }
    #[cfg(not(feature = "plugin-ui"))]
    {
        let _ = desk;
        super::health::UiObservation::unsupported(
            "This Rune build does not include the confined plugin-ui engine; enabling the lab cannot instantiate scripts.",
        )
    }
}

#[cfg(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos")))]
mod on;
#[cfg(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos")))]
pub(crate) use on::{Hooks, PluginUi};

#[cfg(not(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos"))))]
mod off;
#[cfg(not(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos"))))]
pub(crate) use off::{Hooks, PluginUi};
