//! What the plugin surfaces show, from facts the window already holds: each
//! section's rows over this session's terminals. Nothing here draws.

use phux_plugin::sidebar::{SectionSpec, render_row};
use phux_protocol::ids::ResourceId;

/// One terminal of the selected session, as a section's tokens read it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pane<'a> {
    pub(crate) terminal: Option<&'a ResourceId>,
    /// Its tab's place in the session (`{index}`).
    pub(crate) index: usize,
    /// Its tab's label, as the tab strip shows it (`{window}`).
    pub(crate) window: String,
    /// The terminal's own title (`{title}`).
    pub(crate) title: Option<&'a str>,
    /// Where it is, home as `~` (`{cwd}`).
    pub(crate) cwd: Option<String>,
    /// Its last shell command's exit code (`{exit}`).
    pub(crate) exit: Option<i32>,
    /// The declared agent's name and state (`{agent}`, `{state}`).
    pub(crate) agent: Option<&'a str>,
    pub(crate) state: Option<&'static str>,
}

impl Pane<'_> {
    /// One token's value; `None` when the terminal lacks it.
    fn token(&self, token: &str) -> Option<String> {
        match token {
            "window" => Some(self.window.clone()),
            "index" => Some(self.index.to_string()),
            "title" => self.title.map(str::to_owned),
            "cwd" => self.cwd.clone(),
            "exit" => self.exit.map(|code| code.to_string()),
            "agent" => self.agent.map(str::to_owned),
            "state" => self.state.map(str::to_owned),
            _ => None,
        }
    }
}

/// One resolved row and the terminal its press shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Row {
    pub(crate) text: String,
    pub(crate) terminal: Option<ResourceId>,
}

/// One section with the rows its format resolved, in tab then split order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Section {
    pub(crate) title: String,
    /// Rows reserved under the heading, whatever the population.
    pub(crate) reserved: u8,
    pub(crate) rows: Vec<Row>,
}

/// Every spec over `panes`: a terminal rows only when every token resolves.
pub(crate) fn project(specs: &[SectionSpec], panes: &[Pane<'_>]) -> Vec<Section> {
    specs
        .iter()
        .map(|spec| Section {
            title: spec.title.clone(),
            reserved: spec.rows,
            rows: panes
                .iter()
                .filter_map(|pane| {
                    Some(Row {
                        text: render_row(&spec.format, |token| pane.token(token))?,
                        terminal: pane.terminal.cloned(),
                    })
                })
                .collect(),
        })
        .collect()
}

/// The words a heading's count and a section's spare rows say.
pub(crate) fn more(hidden: usize) -> String {
    format!("+{hidden} more")
}
