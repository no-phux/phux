//! `[sidebar] view` and `[sidebar.views.<name>]`: how a sidebar organizes
//! the work, as data.
//!
//! A view names the levels the list nests by, which
//! machines and rows it shows, their order, what starts folded and how
//! dense it draws. Changing how the list is organized is an edit to
//! `config.toml`, never to code; every client that draws a session list
//! reads the same views.
//!
//! [`BUILTIN`] ships a handful; a `[sidebar.views.<name>]` table adds one or
//! replaces the built-in of that name outright (its unset keys are the
//! `sessions` view's, not the replaced built-in's).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The view a client opens with when `[sidebar] view` names none.
pub const DEFAULT_VIEW: &str = "sessions";

/// `[sidebar]`'s view keys. The table's other keys belong to the terminal
/// UI, so this reads only its own and ignores the rest.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct SidebarViews {
    /// The view the sidebar opens with: a built-in (`sessions`, `projects`,
    /// `machines`, `attention`, `flat`) or a `[sidebar.views]` name.
    pub view: Option<String>,
    /// Views by name, beside the built-ins; one with a built-in's name
    /// replaces it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub views: BTreeMap<String, ViewSpec>,
}

impl SidebarViews {
    /// Every view by name: the built-ins in their order (a configured one
    /// of the same name in its place), then the configured ones by name.
    #[must_use]
    pub fn all(&self) -> Vec<(String, ViewSpec)> {
        let mut out: Vec<(String, ViewSpec)> = BUILTIN
            .iter()
            .map(|(name, make)| {
                let spec = self.views.get(*name).cloned().unwrap_or_else(make);
                ((*name).to_owned(), spec)
            })
            .collect();
        out.extend(
            (self.views.iter())
                .filter(|(name, _)| !BUILTIN.iter().any(|(b, _)| b == name))
                .map(|(name, spec)| (name.clone(), spec.clone())),
        );
        out
    }

    /// The view `name` names, if any.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<ViewSpec> {
        self.views
            .get(name)
            .cloned()
            .or_else(|| BUILTIN.iter().find(|(b, _)| *b == name).map(|(_, f)| f()))
    }

    /// The view to open with: `chosen` (a client's remembered pick), else
    /// `[sidebar] view`, else [`DEFAULT_VIEW`]; a name that matches no view
    /// falls through to the next.
    #[must_use]
    pub fn opening(&self, chosen: Option<&str>) -> (String, ViewSpec) {
        [chosen, self.view.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|name| self.get(name).map(|spec| (name.to_owned(), spec)))
            .unwrap_or_else(|| (DEFAULT_VIEW.to_owned(), ViewSpec::default()))
    }
}

/// A level the list nests by, outermost first.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// The machine a session runs on.
    Host,
    /// The project a session works in (a repository, or `phux project link`).
    /// A project with one session stays ungrouped.
    Project,
    /// The phux session.
    Session,
    /// What the work is doing: needs you, working, done, idle.
    State,
    /// What a row is: terminal, document, accessibility tree, pixel surface.
    Kind,
}

impl Level {
    /// The word a path, a setting or a log uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Project => "project",
            Self::Session => "session",
            Self::State => "state",
            Self::Kind => "kind",
        }
    }
}

/// Which machines' work a view lists.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum HostScope {
    /// The machine this window is on, and a hub's satellites.
    Here,
    /// Every machine this client knows: other machines list their sessions
    /// once their group is open, or always when the view has no host level.
    #[default]
    All,
}

/// Which rows a view keeps.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Show {
    /// Every row.
    #[default]
    All,
    /// Rows that are working or need you, and sessions holding one.
    Active,
    /// Rows that need you (blocked, asking, a finished agent unseen).
    Attention,
}

/// The order sessions and groups follow.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// The arranged order: what dragging writes, shared by every client.
    #[default]
    Arranged,
    /// Most recently used first.
    Recent,
    /// By name.
    Name,
    /// What needs you first, then the arranged order.
    Attention,
}

/// A row kind a view may keep.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A terminal, or a tab of them.
    Terminal,
    /// A document: Markdown, a diff, a web page.
    Document,
    /// An accessibility tree mirror.
    Tree,
    /// A pixel surface mirror.
    Surface,
}

impl Kind {
    /// The heading a kind group shows.
    #[must_use]
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Terminal => "Terminals",
            Self::Document => "Documents",
            Self::Tree => "Trees",
            Self::Surface => "Surfaces",
        }
    }
}

/// How tightly rows draw.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    /// Rows with their detail line.
    #[default]
    Comfortable,
    /// One line a row, tighter spacing.
    Compact,
}

/// `[sidebar.views.<name>]`: one way to organize the list. Every key is
/// optional; an unset key is the `sessions` view's.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct ViewSpec {
    /// The name the view picker and palette show; the table's name when unset.
    pub title: Option<String>,
    /// Levels to nest by, outermost first: `host`, `project`, `session`,
    /// `state`, `kind`. `[]` lists every row flat. Default
    /// `["host", "session"]`: sessions over their rows, with a machine
    /// heading only where the view lists more than this one.
    pub group: Vec<Level>,
    /// `"all"` machines (default) or only `"here"`.
    pub hosts: HostScope,
    /// `"all"` rows (default), `"active"` (working or needs you) or
    /// `"attention"` (needs you).
    pub show: Show,
    /// Row kinds to keep: `terminal`, `document`, `tree`, `surface`. `[]`
    /// (default) keeps every kind.
    pub kinds: Vec<Kind>,
    /// `"arranged"` (default: the dragged order), `"recent"`, `"name"` or
    /// `"attention"`.
    pub order: Order,
    /// Levels whose groups start folded; the group holding what you are
    /// looking at starts open, and the machine you are on never folds. A
    /// group you fold or open stays so. Default `["host"]`: other machines
    /// start folded.
    pub fold: Vec<Level>,
    /// A session with one row draws as that row, its name beside it,
    /// instead of a header over one row. Default `false`: every session is
    /// the same label over its rows.
    pub merge_single: bool,
    /// `"comfortable"` (default) or `"compact"`.
    pub density: Density,
    /// Show each row's detail (its path, command or what it is doing).
    /// Default `true`.
    pub detail: bool,
}

impl Default for ViewSpec {
    fn default() -> Self {
        Self {
            title: None,
            group: vec![Level::Host, Level::Session],
            hosts: HostScope::All,
            show: Show::All,
            kinds: Vec::new(),
            order: Order::Arranged,
            fold: vec![Level::Host],
            merge_single: false,
            density: Density::Comfortable,
            detail: true,
        }
    }
}

impl ViewSpec {
    /// Whether the list nests by `level`.
    #[must_use]
    pub fn groups_by(&self, level: Level) -> bool {
        self.group.contains(&level)
    }

    /// The name to show: the title, else `name`.
    #[must_use]
    pub fn title_or<'a>(&'a self, name: &'a str) -> &'a str {
        self.title.as_deref().unwrap_or(name)
    }
}

type Make = fn() -> ViewSpec;

/// The views every client ships, in picker order.
pub const BUILTIN: &[(&str, Make)] = &[
    (DEFAULT_VIEW, || ViewSpec {
        title: Some("Sessions".to_owned()),
        ..ViewSpec::default()
    }),
    ("projects", || ViewSpec {
        title: Some("Projects".to_owned()),
        group: vec![Level::Project, Level::Session],
        fold: Vec::new(),
        ..ViewSpec::default()
    }),
    ("machines", || ViewSpec {
        title: Some("Machines".to_owned()),
        group: vec![Level::Host, Level::Session],
        ..ViewSpec::default()
    }),
    ("attention", || ViewSpec {
        title: Some("Needs attention".to_owned()),
        group: vec![Level::State],
        order: Order::Attention,
        fold: Vec::new(),
        ..ViewSpec::default()
    }),
    ("flat", || ViewSpec {
        title: Some("Flat".to_owned()),
        group: Vec::new(),
        fold: Vec::new(),
        density: Density::Compact,
        ..ViewSpec::default()
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(toml: &str) -> SidebarViews {
        toml::from_str(toml).expect("views parse")
    }

    #[test]
    fn a_view_table_replaces_a_builtin_of_its_name() {
        let views = parse(
            r#"
            view = "projects"
            enabled = true
            [views.projects]
            fold = ["project"]
            "#,
        );
        let (name, spec) = views.opening(None);
        assert_eq!(name, "projects");
        assert_eq!(spec.fold, vec![Level::Project]);
        // Unset keys are the default's, not the built-in's.
        assert_eq!(spec.group, ViewSpec::default().group);
    }

    #[test]
    fn custom_views_follow_the_builtins_and_unknown_names_fall_through() {
        let views = parse(
            r#"
            view = "nope"
            [views.mine]
            group = []
            show = "attention"
            "#,
        );
        let names: Vec<String> = views.all().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names.first().map(String::as_str), Some(DEFAULT_VIEW));
        assert_eq!(names.last().map(String::as_str), Some("mine"));
        assert_eq!(views.opening(Some("gone")).0, DEFAULT_VIEW);
        assert_eq!(views.opening(Some("mine")).1.show, Show::Attention);
    }

    #[test]
    fn a_misspelt_view_key_is_an_error() {
        let err = toml::from_str::<SidebarViews>("[views.x]\ngroupp = []\n");
        assert!(err.is_err());
    }
}
