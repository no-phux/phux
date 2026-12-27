//! The bar: the one of 1.x, as the person's own config has it, told of the
//! session's tabs.

use std::time::{Duration, SystemTime};

use phux_client_core::blocks::{Live, Own, SessionView};
use phux_client_core::pane_label::pane_label;
use phux_core::block::{BlockKey, Outcome, RunState, Tab};
use tokio::time::Instant;

use super::acts::{Does, does};
use super::face::Face;
use crate::attach::driver::chrome::tab_label;
use crate::attach::exec_widgets::{ExecFeedRunners, spawn_exec_feed_runners};
use crate::attach::input_dispatch::args::bar_click_action;
use crate::attach::pane_state::ExitMark;
use crate::render::chrome::status_bar::widgets::WindowInfo;
use crate::render::chrome::status_bar::{
    BarInset, ComposePolicy, Position, StatusBarPainter, make_context,
};

/// How often its clock and what it runs are looked at.
const TICK: Duration = Duration::from_secs(1);

/// The bar, and what it runs for its text.
pub(super) struct Bar {
    painter: StatusBarPainter,
    /// When it is to be looked at again.
    pub(super) next: Instant,
    /// Something may have changed that it is not told of.
    stale: bool,
    _runs: ExecFeedRunners,
}

impl Bar {
    pub(super) fn new(painter: StatusBarPainter) -> Self {
        Self {
            _runs: spawn_exec_feed_runners(painter.exec_feeds()),
            painter,
            next: Instant::now() + TICK,
            stale: true,
        }
    }

    /// Whether it is above the panes.
    pub(super) fn is_on_top(&self) -> bool {
        self.painter.position() == Position::Top
    }

    pub(super) fn tick(&mut self) {
        self.next = Instant::now() + TICK;
        self.stale = true;
    }

    /// Draw it on a screen of this size, unless it is there already. `whole`:
    /// nothing on the screen is to be trusted.
    pub(super) fn write(
        &mut self,
        out: &mut Vec<u8>,
        (cols, rows): (u16, u16),
        session: &str,
        whole: bool,
    ) -> std::io::Result<()> {
        if whole {
            self.painter.invalidate();
        }
        let compose = if std::mem::take(&mut self.stale) || whole {
            ComposePolicy::Always
        } else {
            ComposePolicy::WhenDirty
        };
        let about = make_context(session, SystemTime::now());
        let painter = &mut self.painter;
        painter.paint_outcome(out, BarInset::NONE, cols, rows, &about, compose)?;
        Ok(())
    }
}

/// How a block that does not run ended.
fn ended(view: &SessionView, key: BlockKey) -> Option<String> {
    let run = view.block(key)?.run.as_deref()?;
    if !matches!(
        run.state,
        RunState::Ended | RunState::Failed | RunState::Lost
    ) {
        return None;
    }
    let outcome = run.outcome.as_ref().and_then(|outcome| outcome.known());
    let (status, signal) = match outcome {
        Some(Outcome::Exited { code }) => (Some(*code), None),
        Some(Outcome::Signaled { signal }) => (None, Some(*signal)),
        _ => (None, None),
    };
    Some(ExitMark { status, signal }.compact())
}

/// What a tab is called, and the block its keyboard is for.
pub(super) fn label(own: &Own, view: &SessionView, tab: &Tab) -> (Option<BlockKey>, String) {
    let screen = own.screen_in(view, tab.key);
    let focus = screen.map(|screen| screen.focus);
    let status = focus.and_then(|focus| view.live_of(focus)?.status.as_ref());
    let block = focus.and_then(|focus| view.block(focus));
    let given = tab.name.clone().filter(|name| !name.trim().is_empty());
    let shown = given.or_else(|| {
        pane_label(
            block.and_then(|block| block.name.as_deref()),
            status.and_then(|status| status.title.as_deref()),
            None,
            status.and_then(|status| status.directory.as_deref()),
        )
    });
    let name = shown.unwrap_or_else(|| own.tab_title(view, tab.key));
    (focus, tab_label(name, tab.locked))
}

impl Face {
    /// Tell the bar what is so now.
    pub(super) fn feed_bar(&mut self) {
        let (Some(bar), Some(view)) = (&mut self.bar, self.link.mirror().view()) else {
            return;
        };
        let shown = self.own.screen(view);
        let at = shown.as_ref().and_then(|screen| screen.tab);
        let zoomed = shown.as_ref().is_some_and(|screen| screen.zoomed);
        let asks = |key: BlockKey| view.live_of(key).is_some_and(Live::needs_you);
        let tabs = view.tabs().map(|tab| {
            let (focus, name) = label(&self.own, view, tab);
            let active = Some(tab.key) == at;
            let first = focus.and_then(|focus| ended(view, focus));
            WindowInfo {
                name,
                active,
                zoomed: active && zoomed,
                attention: tab.blocks().any(asks),
                exited: first.or_else(|| tab.blocks().find_map(|key| ended(view, key))),
                ..WindowInfo::default()
            }
        });
        let directory = self.focus.and_then(|focus| {
            let status = view.live_of(focus)?.status.as_ref()?;
            status.directory.clone()
        });
        let painter = &mut bar.painter;
        painter.set_windows(tabs.collect());
        painter.set_focused_cwd(directory);
        painter.set_needs_you(view.blocks().filter(|block| asks(block.key)).count());
        painter.set_prefix_pending(self.person.keys.is_pending());
        painter.set_key_mode(self.person.keys.mode());
    }

    /// What a press on the bar does, in this column.
    pub(super) fn pressed_bar(&self, x: u16) -> Does {
        let painter = self.bar.as_ref().map(|bar| &bar.painter);
        bar_click_action(painter, x).map_or(Does::Nothing, |action| does(&action))
    }
}
