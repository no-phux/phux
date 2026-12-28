//! A text over protocol 2: the line that a person writes in under one that
//! converses, and the links in it.

use phux_client_runtime::local_forward::Open;
use phux_config::open_url::WebLink;
use rune::Tx;

use crate::desk::{Desk, NoticeKind, Pending};
use crate::server::Server;
use crate::server::pane::Pane;
use crate::server::paper::read::{Button, way};

impl Desk {
    /// Whether a text is on the screen that no key does anything to.
    pub(crate) fn reads_paper(&self) -> bool {
        let pane = self.server().and_then(|server| server.pane.as_ref());
        pane.is_some_and(Pane::is_only_read)
    }

    /// Whether the field for messages always stands under what is shown: it is
    /// told things and has no keys.
    pub(crate) fn has_line(&self) -> bool {
        self.server().is_some_and(Server::has_line)
    }

    /// See that the field stands there.
    pub(super) fn stand_line(&mut self) {
        if self.has_line()
            && self.active_composer().is_none()
            && let Some(owner) = self.composer_owner()
        {
            self.phone.composer.stand(owner);
        }
    }

    /// A tap on a link in a text: to another block or session, where its
    /// creator wrote that itself.
    pub(crate) fn follows_link(&mut self, url: &str) {
        let Some(goal) = way(url) else {
            return self.asks_to_visit(url);
        };
        let Some(on) = self.phone.server_mut() else {
            return;
        };
        match on.server.go_way(&goal) {
            Ok(turn) => {
                self.took_turn(turn);
            }
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// A button in the text came to its place, or to another.
    pub(crate) fn button_lies(&mut self, key: &str, now: f64) {
        let on = self.phone.server_mut();
        if let Some(pane) = on.and_then(|on| on.server.pane.as_mut()) {
            pane.button_lies(key, now);
        }
    }

    pub(crate) fn press_in_paper(&mut self, button: &Button, now: f64) {
        let on = self.phone.server_mut();
        if let Some(why) = on.and_then(|on| on.server.press(button, now)) {
            self.say(NoticeKind::Error, why);
        }
    }

    /// A tap on a link in a text, which anybody may have written: its address
    /// is shown before it is opened.
    pub(crate) fn asks_to_visit(&mut self, url: &str) {
        self.pending = WebLink::parse(url).ok().map(Pending::Visit);
    }

    /// The person wants to go there.
    pub(in crate::desk) fn visit(&mut self, link: &WebLink, tx: &mut Tx) {
        match Open::asked(link.as_str()) {
            Some(open) => self.open_page_of_server(&open, tx),
            None => self.open_here(link.as_str(), tx),
        }
    }
}
