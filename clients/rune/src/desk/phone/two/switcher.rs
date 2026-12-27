//! The switcher over a computer of protocol 2: the page of 1.x
//! ([`crate::desk::phone::switcher`]) with its sessions.

use phux_client::blocks::same;
use phux_core::SessionKey;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::desk::phone::previews::{Picture, Preview, PreviewKey, screen};
use crate::desk::phone::switcher::{Pick, Previewed};
use crate::two::Two;

/// How a picture of a session is found again, also after a break.
fn key_of(two: &Two, session: SessionKey) -> Option<PreviewKey> {
    let host = two.host()?;
    let (half, _) = host.as_bytes().split_first_chunk()?;
    let namespace = u64::from_be_bytes(*half);
    Some(PreviewKey::keyed(namespace, same(&session).ok()?))
}

impl Desk {
    pub(in crate::desk::phone) fn picks_of_two(&self) -> Vec<Pick> {
        let Some(two) = self.two() else {
            return Vec::new();
        };
        let sessions = two.sessions().into_iter();
        let keys = sessions.filter_map(|(session, _)| key_of(two, session));
        (0..).zip(keys).map(|(id, key)| Pick { id, key }).collect()
    }

    /// The place in `picks` of the session on the screen.
    pub(in crate::desk::phone) fn pick_on_two(&self, picks: &[Pick]) -> Option<usize> {
        let two = self.two()?;
        let here = key_of(two, two.session()?)?;
        picks.iter().position(|pick| pick.key == here)
    }

    /// The session that the switcher is at. `None` once it is gone.
    fn peeked_on_two(&self) -> Option<(SessionKey, Previewed, usize, usize)> {
        let two = self.two()?;
        let (pick, index, len) = self.phone.as_ref()?.switcher.as_ref()?.at()?;
        let mut sessions = two.sessions().into_iter();
        let (key, name) =
            sessions.find(|(key, _)| key_of(two, *key).as_ref() == Some(&pick.key))?;
        Some((key, Previewed { id: pick.id, name }, index, len))
    }

    pub(in crate::desk::phone) fn previewed_on_two(&self) -> Option<(Previewed, usize, usize)> {
        let (_, session, index, len) = self.peeked_on_two()?;
        Some((session, index, len))
    }

    pub(in crate::desk::phone) fn is_at_session_of_two(&self) -> bool {
        let at = self.peeked_on_two().map(|(key, ..)| key);
        at.is_some() && at == self.two().and_then(Two::session)
    }

    pub(in crate::desk::phone) fn picture_of_two(&self) -> Picture {
        let Some((two, (key, ..))) = self.two().zip(self.peeked_on_two()) else {
            return Picture::Missing;
        };
        if two.session() == Some(key) {
            let frame = two.pane.as_ref().and_then(|pane| pane.frame.clone());
            return frame.map_or(Picture::Missing, |frame| Picture::Shown {
                preview: Preview::live(frame),
                live: true,
            });
        }
        let kept = key_of(two, key).and_then(|key| self.phone.as_ref()?.previews.get(&key));
        match kept {
            Some(preview) => Picture::Shown {
                preview: preview.clone(),
                live: false,
            },
            None if two.has_no_screen(key) => Picture::Missing,
            None => Picture::Waiting,
        }
    }

    pub(in crate::desk::phone) fn keep_picture_of_two(&mut self) {
        let kept = self.two().and_then(|two| {
            let frame = two.pane.as_ref()?.frame.clone()?;
            Some((key_of(two, two.session()?)?, frame))
        });
        if let Some((key, frame)) = kept {
            self.keep_preview(key, frame);
        }
    }

    pub(in crate::desk::phone) fn confirm_on_two(&mut self) {
        let Some((key, ..)) = self.peeked_on_two() else {
            return;
        };
        self.keep_picture_of_two();
        self.close_phone_navigation();
        self.open_session_of_two(key);
    }

    /// Read what the session shows that the switcher is at. Whether something
    /// of it came.
    pub(super) fn poll_switcher_of_two(&mut self) -> bool {
        let at = self.peeked_on_two().map(|(key, ..)| key);
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return false;
        };
        let here = on.two.session();
        match at {
            Some(_) => on.two.peek(at.filter(|_| at != here)),
            None => on.two.end_peek(),
        }
        let front = at.and_then(|key| on.two.front_of(key));
        let caption = front.map(|(_, title)| title).unwrap_or_default();
        let screens = on.two.take_screens();
        let came = !screens.is_empty();
        for (session, json) in screens {
            self.keep_screen_of_two(session, &json);
        }
        let page = self
            .phone
            .as_mut()
            .and_then(|phone| phone.switcher.as_mut());
        let is_new = page.is_some_and(|page| {
            let was = std::mem::replace(&mut page.caption, caption);
            was != page.caption
        });
        came || is_new
    }

    fn keep_screen_of_two(&mut self, session: SessionKey, json: &str) {
        let live = self.two().and_then(|two| two.pane.as_ref()?.frame.clone());
        let colors = screen::colors(live.as_deref(), &self.terminal_theme());
        let frame = screen::screen_frame(json, ResourceId::local(0), colors);
        let key = self.two().and_then(|two| key_of(two, session));
        if let Some((key, frame)) = key.zip(frame) {
            self.keep_preview(key, frame);
        }
    }
}
