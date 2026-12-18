//! The command palette: one field that reaches every terminal, session, and
//! action, ranked by a small fuzzy match.

use phux_client_runtime::control::{PaneDescriptor, SessionDescriptor, Topology};
use phux_client_runtime::project_groups::{Block, GroupRow, group_rows};
use phux_client_runtime::session_order;
use phux_design::palette::{Fields, Query};
use phux_protocol::ids::{ResourceId, SessionKey};

use crate::addressable::Addressable;
use crate::keys::{COMMANDS, ESSENTIALS, Shortcut};

pub(crate) mod phone;
pub(crate) mod sections;

/// One thing the palette can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Mirror(crate::desk::resources::Source),
    StartMirror(crate::desk::resources::Source, String),
    /// List every host's displays and windows.
    Screens,
    /// Start mirroring a target on a host (`None`: this one) and open it.
    Screen(Option<String>, String),
    /// Spawn a split on this hub (`None`) or on a linked satellite.
    SplitHost(
        Option<phux_protocol::ids::SatelliteHost>,
        phux_client_core::layout::SplitDir,
    ),
    /// The tab ID and the destination drawn together. Moving a split to
    /// another tab must invalidate the old finder row even if its pane lives.
    Tab {
        tab: [u8; 16],
        id: ResourceId,
    },
    Terminal {
        id: ResourceId,
        session: String,
    },
    Session(String),
    Action(Shortcut),
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    Extension(phux_plugin::ConfiguredAction, u64),
    MoveToTab,
    /// A theme by id; `None` is System.
    Theme(Option<&'static str>),
    /// A session to create, by the name typed.
    NewSession(String),
    /// A git worktree to create, by the branch typed.
    NewWorktree(String),
    /// A command line to run in a popup.
    Popup(String),
    /// A command line to run in a new tab, which stays on its shell after.
    RunInTab(String),
    /// An absolute path on the pane's host, to insert at its prompt.
    Path(String),
    /// Switch the server's keep-awake mode.
    KeepAwake(phux_config::KeepAwake),
    /// Claim (`true`) or release the view size lock.
    SizeLock(bool),
    /// Organize the sidebar by the `[sidebar.views]` view of this name.
    SidebarView(String),
    PinSession(phux_protocol::ids::AuthorityId, SessionKey, bool),
    /// Stop the forward listening here at this address.
    StopForward(std::net::SocketAddr),
    /// Stop every forward.
    StopForwards,
    /// Forward this port from the pane's machine, for a page that calls it.
    ForwardPort(ResourceId, u16),
    /// A feature's own row, by the id its `Feature::palette` gave it.
    Feature(String),
    /// A Settings row, by its title: a switch flips, anything else opens
    /// Settings at it.
    Setting(&'static str),
}

/// What the palette lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    Mirror(crate::desk::resources::Source),
    /// Terminals, sessions, actions and themes.
    #[default]
    All,
    /// Every chord the app answers to.
    Shortcuts,
    /// The keys worth learning first, then a row to the full list.
    Essentials,
    /// One destination per tab in the displayed session, in strip order.
    Tabs,
    /// Recent sessions, with conversations and creation actions while searching.
    Sessions,
    /// Only sidebar views, including custom views from config.toml.
    SidebarViews,
    /// Themes, previewed as the highlight moves.
    Themes,
    /// Paths on the focused pane's host, in the server's order.
    Paths,
    /// Every host's displays and windows, to mirror one.
    Screens,
    /// A split host picker pinned to the window's current pane selection.
    SplitHosts,
    /// A command line, typed, to run in a popup.
    Popup,
}

impl Mode {
    /// The tab finder lists the strip itself, including its last tab. Other
    /// searches bound the potentially much larger workspace result set.
    pub(crate) fn rendered_rows(self, count: usize) -> usize {
        if self == Self::Tabs {
            count
        } else {
            count.min(ROWS)
        }
    }
}

/// The most rows a general search renders; the highlight stays within them.
/// The shortcut list, every bound command, must fit.
pub(crate) const ROWS: usize = 72;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// Dim text beside the title: the session, or an action's keys.
    pub detail: String,
    pub kind: &'static str,
    pub target: Target,
}

/// A ranked item and the title's matched character positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub item: Item,
    pub score: i32,
    pub matched: Vec<usize>,
}

impl Hit {
    pub(crate) const fn unranked(item: Item) -> Self {
        Self {
            item,
            score: 0,
            matched: Vec::new(),
        }
    }
}

/// Everything the palette lists, in its empty-query order: what `shown`
/// can put on screen (terminals, then documents), then sessions (in the
/// stored `order`), then actions, then themes. Each of `shown` is placed
/// by `place` (`tab 3`), so rows of one name read apart, else by its id.
pub(crate) fn items(
    topology: Option<&Topology>,
    shown: &[Addressable],
    order: &[SessionKey],
    place: impl Fn(&Addressable) -> Option<String>,
) -> Vec<Item> {
    let mut out: Vec<_> = destinations(shown.iter(), |r| {
        let at = place(r).unwrap_or_else(|| r.id.to_string());
        format!("{} · {at}", r.session)
    })
    .collect();
    out.extend(session_items(topology, order));
    for command in COMMANDS.iter().filter(|command| command.listed) {
        out.push(action_item(command, command.hint()));
    }
    out.extend(theme_items());
    out
}

/// Both palettes open the same work. Phones omit tab positions and raw ids.
pub(crate) fn destinations<'a>(
    shown: impl Iterator<Item = &'a Addressable>,
    place: impl Fn(&Addressable) -> String,
) -> impl Iterator<Item = Item> {
    shown.map(move |resource| {
        let kind = resource.work_kind();
        let detail = match kind {
            "conversation" => format!("Resume {} · {}", resource.mirror, resource.session),
            "terminal" => place(resource),
            _ => format!("{} · {}", place(resource), resource.mirror),
        };
        Item {
            title: resource.label.clone(),
            detail,
            kind,
            target: Target::Terminal {
                id: resource.id.clone(),
                session: resource.session.clone(),
            },
        }
    })
}

/// Every theme, System first.
pub(crate) fn theme_items() -> Vec<Item> {
    let mut out = Vec::new();
    out.push(Item {
        title: "Theme: System".to_owned(),
        detail: "follows the OS".to_owned(),
        kind: "theme",
        target: Target::Theme(None),
    });
    for theme in crate::theme::all() {
        out.push(Item {
            title: format!("Theme: {}", theme.name),
            detail: match (theme.id, theme.dark) {
                ("ghostty" | "ghostty-light", _) => "from your Ghostty config",
                ("omarchy", _) => "follows your Omarchy theme",
                (id, _) if id.starts_with("file:") => "from your themes folder",
                (_, true) => "dark",
                (_, false) => "light",
            }
            .to_owned(),
            kind: "theme",
            target: Target::Theme(Some(theme.id)),
        });
    }
    out
}

/// The sessions, each with its terminal count, in the stored `order` and
/// grouped by project: a grouped session names its project, and a linked
/// worktree is marked `└`.
pub(crate) fn session_items(topology: Option<&Topology>, order: &[SessionKey]) -> Vec<Item> {
    let Some(topology) = topology else {
        return Vec::new();
    };
    let listed = topology
        .sessions
        .iter()
        .filter(|s| !crate::desk::quick::hidden(&s.name));
    let mut sessions: Vec<_> = listed.collect();
    session_order::list(&mut sessions, order, |s| s.key, |s| s.touched);
    let item = |index: usize, project: Option<(&str, bool)>| {
        let session = sessions[index];
        // The live panes the graph holds, else the count the server sent.
        let live = topology
            .panes
            .iter()
            .filter(|p| p.session_id == session.id)
            .count();
        let members = if live > 0 {
            live
        } else {
            session.members as usize
        };
        let terminals = phux_design::plural("count.panes", members as u64).unwrap_or_default();
        Item {
            title: match project {
                Some((_, true)) => format!("└ {}", session.name),
                _ => session.name.clone(),
            },
            detail: match project {
                Some((name, _)) => format!("{name} · {terminals}"),
                None => terminals,
            },
            kind: "session",
            target: Target::Session(session.name.clone()),
        }
    };
    project_blocks(&sessions, |_| 0)
        .into_iter()
        .flat_map(|block| match block {
            Block::Single(index) => vec![item(index, None)],
            Block::Project(project) => project
                .members
                .iter()
                .map(|member| item(member.index, Some((&project.name, member.linked))))
                .collect(),
        })
        .collect()
}

/// Sessions grouped by project (ADR-0168), as the TUI sidebar groups them:
/// projects of two or more sessions first, each primary checkout followed
/// by its linked worktrees, then every other session in its place. Order
/// within a group and among the rest is the order `sessions` come in.
pub(crate) fn project_blocks(
    sessions: &[&SessionDescriptor],
    needs_you: impl Fn(u32) -> usize,
) -> Vec<Block> {
    let rows: Vec<GroupRow<'_>> = sessions
        .iter()
        .map(|session| GroupRow {
            project: session.project.as_ref(),
            link: session.project_link.as_deref(),
            label: None,
            needs_you: needs_you(session.id),
        })
        .collect();
    let (mut blocks, singles): (Vec<_>, Vec<_>) = group_rows(&rows, 2)
        .into_iter()
        .partition(|block| matches!(block, Block::Project(_)));
    blocks.extend(singles);
    blocks
}

/// A row creating the session `query` names, unless one has that name.
pub(crate) fn new_session_item(topology: Option<&Topology>, query: &str) -> Option<Item> {
    let name = query.trim();
    let taken = topology.is_some_and(|t| t.sessions.iter().any(|s| s.name == name));
    (!name.is_empty() && !taken).then(|| Item {
        title: format!("New session \u{201c}{name}\u{201d}"),
        detail: "create".to_owned(),
        kind: "action",
        target: Target::NewSession(name.to_owned()),
    })
}

/// A row creating a worktree, and its session, for the branch `query` names.
pub(crate) fn new_worktree_item(query: &str) -> Option<Item> {
    let branch = query.trim();
    (!branch.is_empty() && !branch.contains(char::is_whitespace)).then(|| Item {
        title: format!("New worktree \u{201c}{branch}\u{201d}"),
        detail: "branch and session".to_owned(),
        kind: "action",
        target: Target::NewWorktree(branch.to_owned()),
    })
}

/// A path row: named below `origin` when it lies there.
pub(crate) fn path_item(path: &str, directory: bool, origin: &str) -> Item {
    let shown = crate::paths::relative(path, origin).unwrap_or(path);
    // Control characters never reach the screen raw.
    let shown: String = shown
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect();
    Item {
        title: if directory {
            format!("{shown}/")
        } else {
            shown
        },
        detail: if directory { "folder" } else { "file" }.to_owned(),
        kind: "path",
        target: Target::Path(path.to_owned()),
    }
}

/// Every chord the app answers to, generated from the command table.
#[cfg(test)]
pub(crate) fn shortcut_items() -> Vec<Item> {
    // The bare window is an easter egg: its chord is found, not listed.
    let bound = COMMANDS
        .iter()
        .filter(|c| !c.chords().is_empty() && c.action != Shortcut::Bare);
    bound.map(|c| action_item(c, c.hints())).collect()
}

/// Whether `item`'s detail is its command's built-in chords: one chord or
/// all of them, as the command table spells them.
pub(crate) fn built_in_keys(item: &Item) -> bool {
    let Target::Action(action) = item.target else {
        return false;
    };
    crate::keys::command(action)
        .is_some_and(|c| item.detail == c.hint() || item.detail == c.hints())
}

pub(crate) fn action_item(command: &crate::keys::Command, detail: String) -> Item {
    Item {
        title: command.label(),
        detail,
        kind: "action",
        target: Target::Action(command.action),
    }
}

/// The essentials in teaching order, ending with the row that opens every
/// chord. Picking any row runs it, so reading the list is also trying it.
pub(crate) fn essential_items() -> Vec<Item> {
    let mut out: Vec<_> = ESSENTIALS
        .iter()
        .filter_map(|action| crate::keys::command(*action))
        .map(|c| action_item(c, c.hints()))
        .collect();
    out.push(Item {
        title: "All Keyboard Shortcuts".to_owned(),
        detail: "every chord".to_owned(),
        kind: "action",
        target: Target::Action(Shortcut::KeyboardShortcuts),
    });
    out
}

/// A terminal's name, else what runs in it and where (`claude · phux`):
/// the one rule every client shares (`PaneDescriptor::label`), with the
/// pane's icon in front (`phux_config_core::pane_icon`).
pub(crate) fn pane_label(pane: &PaneDescriptor) -> String {
    phux_config_core::pane_icon::with_icon(
        pane.label(),
        pane.icon.as_deref(),
        pane.foreground.as_deref(),
        pane.cwd.as_deref(),
    )
}

/// `query` against `text` with the matcher every phux palette shares
/// ([`phux_design::palette`]): every word must match, in any order, as
/// fragments or initials, and the matched characters are placed where they
/// read best (word starts, runs). `None` when some word does not match.
fn score(query: &Query, text: &str) -> Option<(i32, Vec<usize>)> {
    let fields = Fields {
        title: text,
        ..Fields::default()
    };
    phux_design::palette::score(query, &fields).map(|hit| (hit.score, hit.title_positions))
}

/// How well `item` matches `query`: its title (lit), else, for less, its
/// detail (the session, or an action's keys).
fn scored(item: &Item, query: &Query, words: &[&str]) -> Option<(i32, Vec<usize>)> {
    // Tab numbers are resolved exactly by the finder. Never fuzzy-match
    // the common ‘Tab’ detail or generic terminal type on every row.
    if matches!(item.target, Target::Tab { .. }) {
        return score(query, &item.title);
    }
    // Only explicit type words: a fuzzy "tm" must not match every terminal.
    let aliases: &[&str] = match &item.target {
        Target::Terminal { .. } => words
            .iter()
            .find(|word| word.eq_ignore_ascii_case(item.kind))
            .map_or(&[][..], std::slice::from_ref),
        // Keep aliases separate so fuzzy matches cannot span unrelated names.
        Target::Action(Shortcut::ReopenClosedTab) => {
            &["reopen closed tab", "reopen pane", "reopen session"]
        }
        Target::Action(Shortcut::LastPane) => &["back", "go back", "previous pane"],
        Target::Action(Shortcut::JumpToAttention) => &["unread", "next unread"],
        Target::Setting(title) => crate::ui::setting_aliases(title),
        _ => &[],
    };
    let fields = Fields {
        title: &item.title,
        aliases,
        // A launch folder describes where New will run, not a name for New.
        detail: (item.kind != "create").then_some(item.detail.as_str()),
    };
    phux_design::palette::score(query, &fields).map(|hit| (hit.score, hit.title_positions))
}

/// The items matching `query`, best first. An empty query keeps list order.
pub(crate) fn rank(items: Vec<Item>, query: &str) -> Vec<Hit> {
    rank_grouped(items, &[], query)
}

/// A tab's terminals, which the palette lists under the tab's title.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TabGroup {
    pub title: String,
    pub session: String,
    pub panes: Vec<ResourceId>,
}

/// [`rank`], with each terminal of `tabs` under a heading for its tab,
/// placed where its best terminal ranks. A tab whose title matches brings
/// all its terminals, and a matched terminal brings its tab's heading.
///
/// The ranking is kept for the same items, tabs and query: the open
/// palette's view, a key and its preview each rank the one list, and a
/// streaming terminal builds the view every frame
/// ([`crate::perf::PALETTE_RANKS`] counts the rankings run).
pub(crate) fn rank_grouped(items: Vec<Item>, tabs: &[TabGroup], query: &str) -> Vec<Hit> {
    type Ranked = (Vec<Item>, Vec<TabGroup>, String, Vec<Hit>);
    const KEEP: usize = 4;
    thread_local! {
        static RANKED: std::cell::RefCell<Vec<Ranked>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    RANKED.with_borrow_mut(|ranked| {
        let same = |(i, t, q, _): &Ranked| *i == items && t == tabs && q == query;
        if let Some(at) = ranked.iter().position(same) {
            let kept = ranked.remove(at);
            let hits = kept.3.clone();
            ranked.insert(0, kept);
            return hits;
        }
        crate::perf::PALETTE_RANKS.incr();
        let hits = ranked_now(&items, tabs, query);
        ranked.insert(0, (items, tabs.to_vec(), query.to_owned(), hits.clone()));
        ranked.truncate(KEEP);
        hits
    })
}

fn tab_of(item: &Item, tabs: &[TabGroup]) -> Option<usize> {
    match &item.target {
        Target::Terminal { id, .. } if item.kind == "terminal" => {
            tabs.iter().position(|tab| tab.panes.contains(id))
        }
        _ => None,
    }
}

fn ranked_now(items: &[Item], tabs: &[TabGroup], query: &str) -> Vec<Hit> {
    let words: Vec<_> = query.split_whitespace().collect();
    let query = Query::parse(query);
    let mut titled: Vec<_> = tabs.iter().map(|tab| score(&query, &tab.title)).collect();
    let mut hits: Vec<Hit> = items
        .iter()
        .filter_map(|item| {
            let by_tab = || Some((titled[tab_of(item, tabs)?].as_ref()?.0 - 1, Vec::new()));
            let (score, matched) = scored(item, &query, &words).or_else(by_tab)?;
            Some(Hit {
                item: item.clone(),
                score,
                matched,
            })
        })
        .collect();
    if !query.is_empty() {
        hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    }
    if tabs.is_empty() {
        return hits;
    }
    // The first pane fixes its tab's position. Later panes join it in rank order.
    let mut positions = vec![None; tabs.len()];
    let mut rows = Vec::with_capacity(hits.len());
    for mut hit in hits {
        let Some(tab) = tab_of(&hit.item, tabs) else {
            rows.push((hit, Vec::new()));
            continue;
        };
        let at = positions[tab].get_or_insert_with(|| {
            let matched = titled[tab].take().map_or_default(|(_, m)| m);
            rows.push((tabs[tab].heading(matched), Vec::new()));
            rows.len() - 1
        });
        hit.item.kind = "pane";
        rows[*at].1.push(hit);
    }
    rows.into_iter()
        .flat_map(|(row, panes)| std::iter::once(row).chain(panes))
        .collect()
}

impl TabGroup {
    fn heading(&self, matched: Vec<usize>) -> Hit {
        Hit {
            item: Item {
                title: self.title.clone(),
                detail: self.session.clone(),
                kind: "tab",
                target: Target::Terminal {
                    id: self.panes[0].clone(),
                    session: self.session.clone(),
                },
            },
            score: 0,
            matched,
        }
    }
}

#[cfg(test)]
mod tests;
