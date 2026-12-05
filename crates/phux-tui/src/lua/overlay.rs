//! [`Asking`] as an overlay: everything goes to the overlay it wraps.

use phux_protocol::input::key::KeyEvent;
use phux_protocol::input::mouse::MouseEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use phux_lua::{Origin, Scope};

use super::{Asking, is_answer, route};
use crate::render::overlay::{OverlayCommand, RenderOverlay, SelectItem};
use crate::render::{ChromeBreakpoints, Theme};

/// Answer the question the moment the overlay commits its answer: the stack
/// drops the overlay (and so cancels an unanswered question) before it runs
/// a committed action.
fn settle(command: OverlayCommand) -> OverlayCommand {
    let OverlayCommand::Commit(resolved) = &command else {
        return command;
    };
    let plugin = resolved.args.get("plugin").and_then(toml::Value::as_str);
    let id = resolved.args.get("id").and_then(toml::Value::as_str);
    match (plugin, id) {
        (Some(plugin), Some(id)) if is_answer(plugin, id) => {
            route(plugin, id, &resolved.args, Scope::new(Origin::Key));
            OverlayCommand::Dismiss
        }
        _ => command,
    }
}

impl RenderOverlay for Asking {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.inner.render(area, buf);
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        let command = self.inner.handle_key(key);
        settle(command)
    }

    fn handle_paste(&mut self, text: &str) {
        self.inner.handle_paste(text);
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        let command = self.inner.handle_mouse(mouse);
        settle(command)
    }

    fn bounds(&self, area: Rect) -> Option<Rect> {
        self.inner.bounds(area)
    }

    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.inner.set_breakpoints(bp);
    }

    fn set_theme(&mut self, theme: &Theme) {
        self.inner.set_theme(theme);
    }

    fn expired(&self) -> bool {
        self.inner.expired()
            || std::time::Instant::now() >= self.until
            || self
                .owner
                .as_ref()
                .is_some_and(|owner| !owner.load(std::sync::atomic::Ordering::Acquire))
    }

    fn survives_resize(&self) -> bool {
        self.inner.survives_resize()
    }

    fn asks(&self) -> bool {
        true
    }

    fn on_viewport_resize(&mut self, pane_cols: u16, pane_rows: u16) {
        self.inner.on_viewport_resize(pane_cols, pane_rows);
    }

    fn refresh_items(&mut self, key: &str, items: &[SelectItem]) -> bool {
        self.inner.refresh_items(key, items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer lands before the stack drops the overlay, whose drop would
    /// otherwise answer `cancelled` first.
    #[test]
    fn a_committed_answer_beats_the_dismissal() {
        let (reply, answers) = std::sync::mpsc::channel();
        let n = super::super::ask(reply);
        let commit = OverlayCommand::Commit(super::super::answer_action(n, Some("b".to_owned())));
        assert_eq!(settle(commit), OverlayCommand::Dismiss);
        assert_eq!(
            answers.try_recv().ok(),
            Some(phux_lua::Answer::Id("b".to_owned()))
        );
        let other = OverlayCommand::Commit(crate::attach::resolved(
            "detach",
            std::collections::BTreeMap::default(),
        ));
        assert_eq!(settle(other.clone()), other);
    }
}
