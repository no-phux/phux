//! A text over protocol 2: the line that a person writes in under one that
//! converses, and the links in it.

use phux_client_runtime::local_forward::Open;
use phux_config::open_url::WebLink;
use rune::Tx;

use crate::desk::{Desk, Pending};
use crate::two::pane::Pane;

impl Desk {
    /// Whether a text is on the screen that no key does anything to.
    pub(crate) fn reads_paper(&self) -> bool {
        let pane = self.two().and_then(|two| two.pane.as_ref());
        pane.is_some_and(Pane::is_only_read)
    }

    /// Whether the field for messages always stands under what is shown: it is
    /// told things and has no keys.
    pub(crate) fn has_line(&self) -> bool {
        self.two().is_some_and(|two| two.has_line())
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

    /// A tap on a link in a text, which anybody may have written: its address
    /// is shown before it is opened.
    pub(crate) fn asks_to_visit(&mut self, url: &str) {
        self.pending = WebLink::parse(url).ok().map(Pending::Visit);
    }

    /// The person wants to go there.
    pub(in crate::desk) fn visit(&mut self, link: &WebLink, tx: &mut Tx) {
        match Open::asked(link.as_str()) {
            Some(open) => self.open_page_of_two(&open, tx),
            None => self.open_here(link.as_str(), tx),
        }
    }
}
