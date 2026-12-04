//! Feature-owned state, presentation, and views.

pub(crate) mod changes;
pub(crate) mod plugins;
pub(crate) mod opencode;

/// The window's feature state: the one `Desk` field a feature under
/// `src/features/` keeps window-scoped state in. A feature with state of its
/// own adds a field here, never to `Desk` (DEVELOP.md, "Shape").
#[derive(Debug, Default)]
pub(crate) struct Features {
    #[cfg_attr(
        not(feature = "opencode-view"),
        expect(dead_code, reason = "empty without opencode-view")
    )]
    pub(crate) opencode: opencode::OpenCode,
}
