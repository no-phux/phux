use serde::{Deserialize, Serialize};

/// A declaration namespace: equal local names across kinds are valid and distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionKind {
    /// Executable action.
    Action,
    /// Declared pane template.
    Pane,
    /// Composition profile.
    Profile,
    /// Link handler.
    Link,
    /// Sidebar section.
    Sidebar,
    /// Status widget.
    Widget,
    /// Theme directory.
    Theme,
    /// Agent facts.
    Agent,
}

/// Collision-safe typed identity, not an ambiguously concatenated string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContributionId {
    /// Manifest plugin identity.
    pub plugin: String,
    /// Plugin-local declaration identity.
    pub local: String,
    /// Declaration namespace.
    pub kind: ContributionKind,
}

impl ContributionId {
    /// Construct a qualified identity in an explicit declaration namespace.
    #[must_use]
    pub fn new(
        kind: ContributionKind,
        plugin: impl Into<String>,
        local: impl Into<String>,
    ) -> Self {
        Self {
            plugin: plugin.into(),
            local: local.into(),
            kind,
        }
    }

    /// Convenient action identity for keybindings and palette admission.
    #[must_use]
    pub fn action(plugin: impl Into<String>, local: impl Into<String>) -> Self {
        Self::new(ContributionKind::Action, plugin, local)
    }
}

impl super::catalog::Contribution {
    /// Typed namespace for this declaration.
    #[must_use]
    pub const fn kind(&self) -> ContributionKind {
        match self {
            Self::Action(_) => ContributionKind::Action,
            Self::Pane(_) => ContributionKind::Pane,
            Self::Profile(_) => ContributionKind::Profile,
            Self::Link(_) => ContributionKind::Link,
            Self::Sidebar(_) => ContributionKind::Sidebar,
            Self::Widget(_) => ContributionKind::Widget,
            Self::Theme(_) => ContributionKind::Theme,
            Self::Agent(_) => ContributionKind::Agent,
        }
    }
}
