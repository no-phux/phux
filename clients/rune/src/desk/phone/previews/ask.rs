//! The switcher's picture of the previewed session: the live grid for the
//! one on screen, which needs no request, else the kept picture at once
//! while a read-only `GET_SCREEN` (with its cells' styles) refreshes it in
//! the background. Every answer is kept, even one for a session the
//! switcher has since paged past.

use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use super::{Preview, screen};
use crate::desk::Desk;

/// How long a read may take before its card says it is loading, in
/// seconds: a read faster than a glance never shows the caption at all.
pub(crate) const LOADING_DELAY: f32 = 0.22;

/// What the switcher's card shows.
#[derive(Debug, Clone)]
pub(crate) enum Picture {
    /// The terminal as it looks; `live` when it is the grid on screen.
    Shown { preview: Preview, live: bool },
    /// On its way, nothing kept yet: asked for, or to be asked once the
    /// connection allows.
    Waiting,
    /// Nothing to show: no terminal, or its read failed.
    Missing,
}

impl Desk {
    /// The previewed session's picture, as the card draws it.
    pub(crate) fn switcher_picture(&self) -> Picture {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.picture_of_two();
        }
        let Some((session, ..)) = self.switcher_selection() else {
            return Picture::Missing;
        };
        if self.switcher_on_current()
            && let Some(frame) = self.shown_frame()
        {
            let preview = Preview::live(frame);
            return Picture::Shown {
                preview,
                live: true,
            };
        }
        if let Some(preview) = self.cached_session_preview(session) {
            let preview = preview.clone();
            return Picture::Shown {
                preview,
                live: false,
            };
        }
        // Only a session with no terminal, or whose read failed, has
        // nothing coming. A read not sent yet (a reconnect the view has not
        // caught up with) is on its way, as `follow_reconnect` asks again.
        let unread = (self.phone.as_ref())
            .and_then(|phone| phone.switcher.as_ref())
            .is_some_and(|page| page.unread);
        let id = session.id;
        let terminal =
            (self.addressable().iter()).any(|r| r.session_id == id && r.kind.is_terminal());
        if terminal && !unread {
            Picture::Waiting
        } else {
            Picture::Missing
        }
    }

    /// Read the previewed session's screen, unless it is the one on screen
    /// (its live grid is the preview) or a read of it is already out.
    pub(in crate::desk::phone) fn request_session_preview(&mut self) {
        let Some((session, ..)) = self.switcher_selection() else {
            return;
        };
        let key = self.preview_key(session);
        let resources = self.addressable();
        let mut terminals = resources
            .iter()
            .filter(|r| r.session_id == session.id && r.kind.is_terminal());
        let pane = self
            .connection
            .shown
            .as_ref()
            .and_then(|shown| terminals.clone().find(|r| r.id == shown.resource))
            .or_else(|| terminals.next());
        let caption = pane.map_or_else(|| "No panes".into(), |pane| pane.label.clone());
        let live = self.switcher_on_current() && self.shown_frame().is_some();
        let asking = self.phone.as_ref().is_some_and(|p| p.previews.asking(&key));
        let request = pane.filter(|_| !live && !asking).and_then(|pane| {
            let client = self.connection.client.as_ref()?;
            let epoch = self.connection.view_epoch;
            let server = self.connection.view_server.as_deref();
            client.with_control(|control| {
                if control.connection_epoch() != epoch
                    || control.server().map(|info| info.id.as_slice()) != server
                {
                    return None;
                }
                let id = control.send_command(Command::GetScreen {
                    terminal_id: pane.id.clone(),
                    request_scrollback: None,
                    cells: true,
                    format: 0,
                });
                Some((id, pane.id.clone()))
            })
        });
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        if let Some((id, terminal)) = request {
            phone.previews.ask(id, key, terminal);
        }
        if let Some(page) = phone.switcher.as_mut() {
            page.caption = caption;
        }
    }

    /// A screen read the switcher asked for came back: kept for its
    /// session, whichever the switcher shows now. False when it was not
    /// one of the switcher's.
    pub(in crate::desk) fn session_preview_result(
        &mut self,
        id: u32,
        result: &CommandResult,
    ) -> bool {
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let Some((key, terminal)) = phone.previews.answered(id) else {
            return false;
        };
        let frame = match result {
            CommandResult::OkWith(CommandValue::Json(json)) => {
                let live = self.shown_frame();
                let colors = screen::colors(live.as_deref(), &self.terminal_theme());
                screen::screen_frame(json, terminal, colors)
            }
            _ => None,
        };
        let Some(frame) = frame else {
            // Nothing to wait for: say so, if it is the one previewed.
            let previewed = self.switcher_selection().map(|(s, ..)| self.preview_key(s));
            if previewed.as_ref() == Some(&key)
                && let Some(page) = self.phone.as_mut().and_then(|p| p.switcher.as_mut())
            {
                page.unread = true;
            }
            return true;
        };
        self.keep_preview(key, frame);
        true
    }

    /// The server answers the previewed session's read with `rows`, as
    /// `poll` hands an answer over; with no read out (a window whose
    /// client is not the server's), the answer lands as one would.
    #[cfg(test)]
    pub(crate) fn answer_switcher_read(&mut self, rows: &[&str]) {
        let Some((session, ..)) = self.switcher_selection() else {
            return;
        };
        let key = self.preview_key(session);
        let json = serde_json::json!({ "cols": 80, "rows": 24, "lines": rows }).to_string();
        let asked = self.phone.as_ref().and_then(|phone| {
            let asked = phone.previews.asked.iter().find(|asked| asked.key == key)?;
            Some(asked.id)
        });
        if let Some(id) = asked {
            self.session_preview_result(id, &CommandResult::OkWith(CommandValue::Json(json)));
            return;
        }
        let terminal = phux_protocol::ids::ResourceId::local(session.id);
        let frame = self.read_screen(rows, terminal);
        self.keep_preview(key, frame);
    }

    /// `rows` on an 80 by 24 screen of `terminal`, as a read answers them.
    #[cfg(test)]
    pub(crate) fn read_screen(
        &self,
        rows: &[&str],
        terminal: phux_protocol::ids::ResourceId,
    ) -> std::sync::Arc<phux_client_runtime::publication::GridFrame> {
        let json = serde_json::json!({ "cols": 80, "rows": 24, "lines": rows }).to_string();
        let colors = screen::colors(self.shown_frame().as_deref(), &self.terminal_theme());
        screen::screen_frame(&json, terminal, colors).expect("a screen")
    }
}
