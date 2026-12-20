//! Per-client interval runners behind `exec` status widgets: one bounded,
//! `kill_on_drop` child per [`ExecFeed`] run, killed at its timeout; a
//! failed run keeps the last output. Cadence, deadline, output bound and
//! failure handling are `phux_plugin::widgets`, which the desktop app shares.

use crate::render::chrome::status_bar::widgets::ExecFeed;

/// Owner of the spawned runner tasks. Aborting on drop ties the runners'
/// lifetime to the attach loop that spawned them — a detach/switch tears
/// the tasks (and via `kill_on_drop`, their children) down.
#[derive(Debug, Default)]
pub(super) struct ExecFeedRunners {
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for ExecFeedRunners {
    fn drop(&mut self) {
        for handle in &self.handles {
            handle.abort();
        }
    }
}

/// Spawn one interval runner per feed. An empty feed list (no `exec`
/// widgets configured) spawns nothing.
pub(super) fn spawn_exec_feed_runners(feeds: Vec<ExecFeed>) -> ExecFeedRunners {
    ExecFeedRunners {
        handles: feeds
            .into_iter()
            .map(|feed| tokio::spawn(run_feed(feed)))
            .collect(),
    }
}

/// Drive one feed forever with the cadence every client shares
/// ([`phux_plugin::widgets::drive`]): run at once, then on every tick.
async fn run_feed(feed: ExecFeed) {
    let command = feed.command().clone();
    phux_plugin::widgets::drive(command, move |line| feed.apply_output(&line)).await;
}

/// Execute the feed's command once, bounded, and fold its first line into
/// the cache. Failures (spawn error, timeout) keep the previous output and
/// log — a broken widget script must never take down the attach loop.
#[cfg(test)]
async fn run_once(feed: &ExecFeed) {
    if let Some(line) = phux_plugin::widgets::run_once(feed.command()).await {
        feed.apply_output(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::chrome::status_bar::widgets::{StatusWidget, WidgetContext, WidgetRegistry};
    use phux_config::WidgetSpec;
    use std::time::Duration;
    use std::time::UNIX_EPOCH;

    fn exec_widget(cmd: &str) -> Box<dyn StatusWidget> {
        let spec = WidgetSpec {
            kind: "exec".to_owned(),
            opts: std::iter::once(("command".to_owned(), toml::Value::String(cmd.to_owned())))
                .collect(),
        };
        WidgetRegistry::with_builtins()
            .build(&spec)
            .expect("exec widget builds")
    }

    fn rendered(widget: &dyn StatusWidget) -> String {
        widget
            .render(&WidgetContext::new(UNIX_EPOCH, "", "C-a", &[]))
            .cells
            .iter()
            .filter_map(|c| c.text.first())
            .collect()
    }

    /// End-to-end through the real child-process path: one bounded run of
    /// a `/bin/sh -c` command lands its stdout in the widget's cache
    /// without the render loop's involvement.
    #[tokio::test]
    async fn run_once_feeds_command_stdout_into_the_widget() {
        let widget = exec_widget("printf 'BAT 87%%'");
        let feed = widget.exec_feed().expect("exec feed");
        assert_eq!(rendered(widget.as_ref()), "", "empty before the run");
        run_once(&feed).await;
        assert_eq!(rendered(widget.as_ref()), "BAT 87%");
    }

    /// A failing run keeps the previous output rather than blanking the
    /// bar (and must not panic the runner).
    #[tokio::test]
    async fn failed_run_keeps_last_output() {
        let widget = exec_widget("printf ok");
        let feed = widget.exec_feed().expect("exec feed");
        run_once(&feed).await;
        assert_eq!(rendered(widget.as_ref()), "ok");
        // A spawn failure: argv[0] does not exist (direct argv, no shell).
        let missing = crate::render::chrome::status_bar::widgets::ExecWidget::new(
            vec!["/nonexistent/phux-widget".to_owned()],
            Duration::from_secs(1),
            true,
        );
        let missing_feed = missing.exec_feed().expect("exec feed");
        run_once(&missing_feed).await;
        // The healthy widget's cache is untouched; the broken one stays empty.
        assert_eq!(rendered(widget.as_ref()), "ok");
        assert_eq!(rendered(&missing), "");
    }

    /// Non-zero exits still render their stdout (statusline convention).
    #[tokio::test]
    async fn non_zero_exit_still_applies_stdout() {
        let widget = exec_widget("printf degraded; exit 3");
        let feed = widget.exec_feed().expect("exec feed");
        run_once(&feed).await;
        assert_eq!(rendered(widget.as_ref()), "degraded");
    }
}
