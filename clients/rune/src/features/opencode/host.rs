//! `Desk` as session-view's host. The timeline's state lives in
//! `Desk::features.opencode`; these are its accessors and the callbacks
//! the timeline uses. The composer and the docks are `compose`'s.

use std::collections::HashMap;

use opencode_kit::model::Transcript;
use rune::Tx;
use rune_knobs::Knobs;
use session_view::TimelineHost;
use session_view::{copied, diagram, disclosure, images, jump, line_reveal, working};

use crate::desk::Desk;

/// The schemes a link in a timeline opens with: the web and mail, never a
/// file or an app's own scheme.
pub(super) fn openable(url: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    })
}

impl TimelineHost for Desk {
    fn knobs(&self) -> &Knobs {
        &self.features.opencode.knobs
    }

    fn clock(&self) -> f64 {
        self.features.opencode.clock
    }

    fn now_ms(&self) -> i64 {
        self.features.opencode.now_ms
    }

    fn active_session_id(&self) -> Option<&str> {
        self.features.opencode.active.as_deref()
    }

    fn transcript(&self, session: &str) -> Option<&Transcript> {
        let held = self.features.opencode.sessions.get(session)?;
        Some(&held.transcript)
    }

    fn transcript_version(&self, session: &str) -> Option<u64> {
        Some(self.features.opencode.sessions.get(session)?.version)
    }

    fn transcript_source_id(&self) -> u64 {
        u64::from(rune::Tracked::id(&self.features.opencode.sessions))
    }

    fn session_title(&self, session: &str) -> Option<String> {
        self.features.opencode.titles.get(session).cloned()
    }

    fn user_menu(
        &self,
        p: &session_view::palette::Pal,
        _session: &str,
        id: &str,
        body: &str,
        _pending: bool,
    ) -> Option<rune::El> {
        // The desktop corner action overlays the first line instead of
        // reserving space. Keep long commands readable on the phone.
        if self.phone.is_some() {
            return None;
        }
        session_view::timeline::default_user_menu(self, p, id, body)
    }

    fn wrap_code_blocks(&self) -> bool {
        self.phone.is_some()
    }

    fn code_wrap_overrides(&self) -> Option<&HashMap<String, bool>> {
        let overrides = &self.features.opencode.code_wrap;
        (!overrides.is_empty()).then_some(overrides)
    }

    fn set_code_wrap_override(&mut self, key: String, wrap: Option<bool>) {
        let overrides = &mut self.features.opencode.code_wrap;
        if let Some(wrap) = wrap {
            overrides.insert(key, wrap);
        } else {
            overrides.remove(&key);
        }
    }

    fn is_session_stopped(&self, session: &str) -> bool {
        self.features.opencode.compose.stopping(session)
    }

    fn session_waiting(&self, session: &str) -> Option<session_view::working::Waiting> {
        self.features.opencode.compose.waiting(session)
    }

    fn loading_error(&self, session: &str) -> Option<&str> {
        self.features.opencode.live.loading_error(session)
    }

    fn retry_loading(&mut self, session: &str, _tx: &mut Tx) {
        self.features.opencode.live.retry_loading(session);
    }

    fn focus_composer(&mut self, tx: &mut Tx) {
        if super::compose::writable_front(self).is_some() {
            use session_view::composer::ComposerHost as _;
            self.composer_edit_mut().focused = true;
            tx.focus("prompt", false);
        }
    }

    fn for_each_tracked_session(&self, mut f: impl FnMut(&str)) {
        self.features.opencode.sessions.keys().for_each(|id| f(id));
    }

    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        if openable(url) {
            let _ = tx.open_url(url);
        }
    }

    fn expanded(&self) -> &disclosure::Disclosures {
        &self.features.opencode.view.expanded
    }
    fn expanded_mut(&mut self) -> &mut disclosure::Disclosures {
        &mut self.features.opencode.view.expanded
    }
    fn copied_state(&self) -> &copied::Copied {
        &self.features.opencode.view.copied
    }
    fn copied_state_mut(&mut self) -> &mut copied::Copied {
        &mut self.features.opencode.view.copied
    }
    fn working_state(&self) -> &working::Working {
        &self.features.opencode.view.working
    }
    fn working_state_mut(&mut self) -> &mut working::Working {
        &mut self.features.opencode.view.working
    }
    fn diagrams(&self) -> &diagram::Diagrams {
        &self.features.opencode.view.diagram
    }
    fn diagrams_mut(&mut self) -> &mut diagram::Diagrams {
        &mut self.features.opencode.view.diagram
    }
    fn media_store(&self) -> &images::MediaStore {
        &self.features.opencode.view.media
    }
    fn media_store_mut(&mut self) -> &mut images::MediaStore {
        &mut self.features.opencode.view.media
    }
    fn line_hold(&self) -> &line_reveal::Hold {
        &self.features.opencode.view.line_hold
    }
    fn line_hold_mut(&mut self) -> &mut line_reveal::Hold {
        &mut self.features.opencode.view.line_hold
    }
    fn ends(&self) -> &jump::Ends {
        &self.features.opencode.view.ends
    }
    fn ends_mut(&mut self) -> &mut jump::Ends {
        &mut self.features.opencode.view.ends
    }
    fn math_client(&self) -> Option<&rune_kit::math::Client> {
        Some(&self.features.opencode.view.math)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_and_mail_links_open() {
        for url in ["https://phux.sh", "HTTP://example.com/a", "mailto:a@b.c"] {
            assert!(super::openable(url), "{url}");
        }
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "vscode://x",
            "ftp://a",
        ] {
            assert!(!super::openable(url), "{url}");
        }
    }
}
