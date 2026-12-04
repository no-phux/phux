//! Without the `plugin-ui` build (or off the desktop): no state, and every
//! seam answers as the window does without the feature.

/// No plugin UI state.
#[derive(Debug, Default)]
pub(crate) struct PluginUi;

/// No seams: the trait's defaults.
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {}
