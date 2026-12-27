//! A tap on a link that a program over protocol 2 shows. One to `localhost`
//! is a page of that computer, so its port is had here first.

use std::sync::Arc;

use phux_client::blocks::forward::{Ports, Said};
use phux_client::blocks::{State, Tries};
use phux_client_runtime::Target;
use phux_client_runtime::local_forward::Open;
use phux_client_runtime::local_forward::open::refusal;
use rune::Tx;

use super::OnPhone;
use super::version::NAME;
use crate::desk::phone::Phone;
use crate::desk::{Desk, NoticeKind};
use crate::links;

impl OnPhone {
    /// The way to it. Where a 1.x server has the port, it is beside that.
    pub(super) fn way(&self) -> Option<Target> {
        let target = self.target.clone()?;
        let beside = match self.two.computer.state() {
            State::Here(welcome) if welcome.old_too => target.beside_old(),
            _ => None,
        };
        Some(beside.unwrap_or(target))
    }

    /// What there is to tell of its ports.
    fn hear_ports(&self) -> Vec<(NoticeKind, String)> {
        let said = self.ports.as_ref().map(Ports::said).unwrap_or_default();
        let name = &self.two.name;
        let words = said.into_iter().map(|said| match said {
            Said::Failed(why) => (
                NoticeKind::Error,
                format!("Couldn't load from {name}: {why}"),
            ),
            Said::Stopped(one) => {
                let (port, to) = (one.local.port(), one.remote.port);
                let words =
                    format!("Another client stopped forwarding localhost:{port} → {name}:{to}");
                (NoticeKind::Info, words)
            }
        });
        words.collect()
    }
}

impl Desk {
    /// Open the link under a tap. False: there is none.
    pub(super) fn follow_in_two(&mut self, at: [f32; 2], tx: &mut Tx) -> bool {
        let link = self.cell_of_two(at).and_then(|(column, row)| {
            let frame = self.two()?.pane.as_ref()?.frame.as_ref()?;
            links::at(frame, column, row)
        });
        let Some(link) = link else {
            return false;
        };
        if let Some(why) = links::refusal(&link.url, true) {
            self.say(NoticeKind::Error, why);
        } else if let Some(open) = Open::asked(&link.url) {
            self.open_page_of_two(&open, tx);
        } else {
            self.open_here(&link.url, tx);
        }
        true
    }

    /// Open a page of the computer, or a sign-in that comes back to it.
    pub(super) fn open_page_of_two(&mut self, open: &Open, tx: &mut Tx) {
        let url = self.ports_of_two().and_then(|(name, ports)| {
            let local = ports.open(open.port(), open.wanted());
            local
                .map(|local| open.at(local.port()))
                .map_err(|why| refusal(name, open.port(), &why))
        });
        match url {
            Ok(url) => {
                self.open_forwarded(&url, tx);
            }
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// The ports of the computer on the screen, and its name.
    fn ports_of_two(&mut self) -> Result<(&str, &Ports), String> {
        if let Some(why) = crate::desk::local_forward::forbidden() {
            return Err(why);
        }
        let gone = || crate::desk::notice::NOT_CONNECTED.to_owned();
        let waker = self.waker.clone();
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        let on = on.ok_or_else(gone)?;
        if on.ports.is_none() {
            let (way, waker) = on.way().zip(waker).ok_or_else(gone)?;
            let ports = Ports::new(way, NAME, Tries::default(), Arc::new(move || waker()));
            on.ports = Some(ports.map_err(|why| why.to_string())?);
        }
        let ports = on.ports.as_ref().ok_or_else(gone)?;
        Ok((&on.two.name, ports))
    }

    /// End a port that is had here.
    pub(super) fn stop_port_of_two(&mut self, local: std::net::SocketAddr) {
        let on = self.phone.as_ref().and_then(Phone::two);
        let ports = on.and_then(|on| on.ports.as_ref());
        if ports.is_some_and(|ports| ports.close(local)) {
            let words = format!("Stopped forwarding localhost:{}", local.port());
            self.say(NoticeKind::Info, words);
        }
    }

    /// Say what became of the ports of the computers this phone holds.
    pub(super) fn poll_ports_of_two(&mut self) -> bool {
        let Some(slot) = self.phone.as_ref().map(|phone| &phone.two) else {
            return false;
        };
        let said: Vec<_> = slot.all().flat_map(OnPhone::hear_ports).collect();
        let is_news = !said.is_empty();
        for (kind, words) in said {
            self.say(kind, words);
        }
        is_news
    }
}
