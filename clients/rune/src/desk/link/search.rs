//! Finding the local server off the UI thread (installing phux first when
//! asked), and adopting what the search found.

use phux_client_runtime::{Client, Target};

use super::{Desk, LEFTOVER, NoticeKind, Replacement, now};
use crate::launch::Resolved;

impl Desk {
    /// Ask the CLI for the local server on a worker. The answer is never
    /// waited for: a stale one is dropped by `pump_link`. An install under
    /// way finds the server when it's done.
    pub(in crate::desk) fn find_server(&mut self) {
        if !self.link.installing {
            self.search(false);
        }
    }

    /// Install phux the way `curl … | sh` would, then find its server.
    pub fn install_phux(&mut self) {
        if !self.link.installing {
            self.link.installing = true;
            self.link.install_failed = None;
            self.search(true);
        }
    }

    fn search(&mut self, install: bool) {
        self.link.attempt += 1;
        self.link.finding = true;
        self.link.last_ensure = Some(now(&self.link));
        let attempt = self.link.attempt;
        let launch = self.launch.clone();
        let sender = self.link.found.sender.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let found = if install {
                crate::launch::install().map(|()| launch.ensured())
            } else {
                Ok(launch.ensured())
            };
            let _ = sender.send((attempt, found));
            if let Some(waker) = waker {
                waker();
            }
        });
    }

    /// Start the updater once it knows which CLI and server it manages.
    pub(in crate::desk) fn start_updater(&mut self) {
        if self.native.is_some() || !self.is_main() {
            return;
        }
        if std::mem::replace(&mut self.link.updater_started, true) {
            return;
        }
        if let Some(waker) = self.waker.clone() {
            self.updater.start(waker);
        }
    }

    pub(in crate::desk) fn pump_link(&mut self) -> bool {
        let mut changed = false;
        while let Ok((attempt, found)) = self.link.found.receiver.try_recv() {
            if attempt == self.link.attempt {
                self.link.finding = false;
                self.link.installing = false;
                match found {
                    Ok(found) => {
                        if found.phux.is_some() {
                            self.link.install_failed = None;
                        }
                        self.adopt(found);
                    }
                    Err(why) => self.link.install_failed = Some(why),
                }
                changed = true;
            }
        }
        changed
    }

    /// The worker answered. A window on a remote only learns what to update.
    pub(super) fn adopt(&mut self, found: Resolved) {
        let moved = found.socket.is_ok() && found.socket != self.launch.socket;
        self.machines.phux = found.phux.clone();
        // A failed search says nothing about where the server is.
        if let Ok(socket) = &found.socket {
            self.updater.target = found.phux.clone().zip(Some(socket.clone()));
            crate::standing::follow(found.phux.as_ref(), socket);
            self.launch.socket = found.socket.clone();
        }
        self.updater
            .target
            .take_if(|_| self.updater.install.is_err() || found.aimed);
        self.start_updater();
        self.launch.phux = found.phux;
        if self.machines.current.is_some() {
            return;
        }
        match found.socket {
            Err(why) => self.connection.error = Some(why),
            Ok(socket) => {
                self.connection.error = None;
                self.reach(socket, moved);
                // Moving forgets what the last server left to say.
                if moved && found.leftover {
                    self.link.moved = Some((NoticeKind::Tip, LEFTOVER.to_owned()));
                }
            }
        }
    }

    /// The local server is up at `socket`: use it, by the client that's
    /// still dialing when that client can get there.
    pub(super) fn reach(&mut self, socket: std::path::PathBuf, moved: bool) {
        self.launch.socket = Ok(socket.clone());
        let keeps = |client: &Client| !moved && !client.status().is_terminal();
        if let Some(client) = self
            .connection
            .client
            .as_ref()
            .filter(|client| keeps(client))
        {
            return client.nudge();
        }
        if moved {
            self.replace_connection(Replacement::Machine);
        } else if self.connection.client.is_some() {
            self.renew();
        }
        self.connect(Target::uds(socket));
    }
}
