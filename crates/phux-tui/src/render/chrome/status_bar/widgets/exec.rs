//! `exec` widget — the first output line of a user-supplied program
//! (`docs/status-bar.md#widget-kinds`).
//!
//! The widget never runs anything: the host runs each [`ExecFeed`]'s command
//! on its interval and pushes stdout through [`ExecFeed::apply_output`], so
//! render only reads a cached strip and never blocks the paint loop.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_config::widget::kinds::exec::{ExecOpts, parse};
use phux_plugin::widgets::ExecCommand;

use super::{Cell, StatusWidget, WidgetCells, WidgetContext, WidgetError};

/// Shared handle between an [`ExecWidget`] (reader) and the host's interval
/// runner (writer); clones share one cache.
#[derive(Debug, Clone)]
pub struct ExecFeed {
    /// Command argv and cadence, floored to
    /// [`phux_plugin::widgets::MIN_INTERVAL`].
    command: ExecCommand,
    /// Interpret SGR escapes into cell styles, or strip them.
    parse_ansi: bool,
    cells: Arc<Mutex<WidgetCells>>,
}

impl ExecFeed {
    fn new(argv: Vec<String>, interval: Duration, parse_ansi: bool) -> Self {
        Self {
            command: ExecCommand::new(argv, interval),
            parse_ansi,
            cells: Arc::new(Mutex::new(WidgetCells::from_text(""))),
        }
    }

    /// Command argv the host should execute.
    #[must_use]
    pub fn argv(&self) -> &[String] {
        &self.command.argv
    }

    /// Run cadence the host should schedule at.
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.command.interval
    }

    /// The command the host runs ([`phux_plugin::widgets::drive`]).
    #[must_use]
    pub const fn command(&self) -> &ExecCommand {
        &self.command
    }

    /// Fold one completed run's stdout into the cached strip: first line
    /// only, SGR-parsed or escape-stripped per `parse-ansi`.
    pub fn apply_output(&self, stdout: &str) {
        let line = stdout.lines().next().unwrap_or("");
        let cells = if self.parse_ansi {
            parse_ansi_line(line)
        } else {
            WidgetCells::from_text(&strip_escapes(line))
        };
        if let Ok(mut cached) = self.cells.lock() {
            *cached = cells;
        }
    }

    fn snapshot(&self) -> WidgetCells {
        self.cells
            .lock()
            .map_or_else(|_| WidgetCells::from_text(""), |cached| cached.clone())
    }
}

/// `exec` widget: renders the feed's cached output.
#[derive(Debug)]
pub struct ExecWidget {
    feed: ExecFeed,
}

impl ExecWidget {
    /// Construct an `ExecWidget` (and its feed) from resolved options.
    #[must_use]
    pub fn new(argv: Vec<String>, interval: Duration, parse_ansi: bool) -> Self {
        Self {
            feed: ExecFeed::new(argv, interval, parse_ansi),
        }
    }
}

impl StatusWidget for ExecWidget {
    fn render(&self, _ctx: &WidgetContext<'_>) -> WidgetCells {
        self.feed.snapshot()
    }

    fn poll_interval(&self) -> Option<Duration> {
        Some(self.feed.interval())
    }

    fn exec_feed(&self) -> Option<ExecFeed> {
        Some(self.feed.clone())
    }
}

pub(super) fn factory(
    opts: &BTreeMap<String, toml::Value>,
) -> Result<Box<dyn StatusWidget>, WidgetError> {
    let ExecOpts {
        argv,
        interval,
        parse_ansi,
    } = parse(opts)?;
    Ok(Box::new(ExecWidget::new(argv, interval, parse_ansi)))
}

/// Interpret one output line into styled cells
/// ([`phux_plugin::widgets::parse_ansi_line`], which every client shares).
fn parse_ansi_line(line: &str) -> WidgetCells {
    let cells = phux_plugin::widgets::parse_ansi_line(line)
        .into_iter()
        .map(|c| Cell {
            text: smallvec::smallvec![c.ch],
            style: c.style,
            hit: None,
        })
        .collect();
    WidgetCells { cells }
}

/// Strip escape sequences and control bytes without interpreting them.
fn strip_escapes(line: &str) -> String {
    phux_plugin::widgets::strip_escapes(line)
}

#[cfg(test)]
mod tests;
