//! The switcher over a computer of protocol 2: the page of 1.x
//! ([`crate::desk::phone::switcher`]) with its sessions.

use phux_client::blocks::same;
use phux_core::SessionKey;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;
use crate::desk::phone::previews::{Picture, Preview, PreviewKey, screen};
use crate::desk::phone::switcher::{Pick, Previewed};
use crate::server::Server;

/// How a picture of a session is found again, also after a break.
fn key_of(server: &Server, session: SessionKey) -> Option<PreviewKey> {
    let host = server.host()?;
    let (half, _) = host.as_bytes().split_first_chunk()?;
    let namespace = u64::from_be_bytes(*half);
    Some(PreviewKey::keyed(namespace, same(&session).ok()?))
}

impl Desk {
    pub(in crate::desk::phone) fn picks_of_server(&self) -> Vec<Pick> {
        let Some(server) = self.server() else {
            return Vec::new();
        };
        let sessions = server.sessions().into_iter();
        let keys = sessions.filter_map(|(session, _)| key_of(server, session));
        (0..).zip(keys).map(|(id, key)| Pick { id, key }).collect()
    }

    /// The place in `picks` of the session on the screen.
    pub(in crate::desk::phone) fn pick_on_server(&self, picks: &[Pick]) -> Option<usize> {
        let server = self.server()?;
        let here = key_of(server, server.session()?)?;
        picks.iter().position(|pick| pick.key == here)
    }

    /// The session that the switcher is at. `None` once it is gone.
    fn peeked_on_server(&self) -> Option<(SessionKey, Previewed, usize, usize)> {
        let server = self.server()?;
        let (pick, index, len) = self.phone.switcher.as_ref()?.at()?;
        let mut sessions = server.sessions().into_iter();
        let (key, name) =
            sessions.find(|(key, _)| key_of(server, *key).as_ref() == Some(&pick.key))?;
        Some((key, Previewed { id: pick.id, name }, index, len))
    }

    pub(in crate::desk::phone) fn previewed_on_server(&self) -> Option<(Previewed, usize, usize)> {
        let (_, session, index, len) = self.peeked_on_server()?;
        Some((session, index, len))
    }

    pub(in crate::desk::phone) fn is_at_session_of_server(&self) -> bool {
        let at = self.peeked_on_server().map(|(key, ..)| key);
        at.is_some() && at == self.server().and_then(Server::session)
    }

    pub(in crate::desk::phone) fn picture_of_server(&self) -> Picture {
        let Some((server, (key, ..))) = self.server().zip(self.peeked_on_server()) else {
            return Picture::Missing;
        };
        if server.session() == Some(key) {
            let frame = server.pane.as_ref().and_then(|pane| pane.frame.clone());
            return frame.map_or(Picture::Missing, |frame| Picture::Shown {
                preview: Preview::live(frame),
                live: true,
            });
        }
        let kept = key_of(server, key).and_then(|key| self.phone.previews.get(&key));
        match kept {
            Some(preview) => Picture::Shown {
                preview: preview.clone(),
                live: false,
            },
            None if server.has_no_screen(key) => Picture::Missing,
            None => Picture::Waiting,
        }
    }

    pub(in crate::desk::phone) fn keep_picture_of_server(&mut self) {
        let kept = self.server().and_then(|server| {
            let frame = server.pane.as_ref()?.frame.clone()?;
            Some((key_of(server, server.session()?)?, frame))
        });
        if let Some((key, frame)) = kept {
            self.keep_preview(key, frame);
        }
    }

    pub(in crate::desk::phone) fn confirm_on_server(&mut self) {
        let Some((key, ..)) = self.peeked_on_server() else {
            return;
        };
        self.keep_picture_of_server();
        self.close_phone_navigation();
        self.open_session_of_server(key);
    }

    /// Read what the session shows that the switcher is at. Whether something
    /// of it came.
    pub(super) fn poll_switcher_of_server(&mut self) -> bool {
        let at = self.peeked_on_server().map(|(key, ..)| key);
        let Some(on) = self.phone.server_mut() else {
            return false;
        };
        let here = on.server.session();
        match at {
            Some(_) => on.server.peek(at.filter(|_| at != here)),
            None => on.server.end_peek(),
        }
        let front = at.and_then(|key| on.server.front_of(key));
        let caption = front.map_or_default(|(_, title)| title);
        let screens = on.server.take_screens();
        let came = !screens.is_empty();
        for (session, json) in screens {
            self.keep_screen_of_server(session, &json);
        }
        let page = self.phone.switcher.as_mut();
        let is_new = page.is_some_and(|page| {
            let was = std::mem::replace(&mut page.caption, caption);
            was != page.caption
        });
        came || is_new
    }

    fn keep_screen_of_server(&mut self, session: SessionKey, json: &str) {
        let live = self
            .server()
            .and_then(|server| server.pane.as_ref()?.frame.clone());
        let colors = screen::colors(live.as_deref(), &self.terminal_theme());
        let frame = screen::screen_frame(json, ResourceId::local(0), colors);
        let key = self.server().and_then(|server| key_of(server, session));
        if let Some((key, frame)) = key.zip(frame) {
            self.keep_preview(key, frame);
        }
    }
}
