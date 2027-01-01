//! Takes connections from the server to the computers that are linked, and says
//! what is there.

use std::net::IpAddr;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use phux_protocol::v2::client::To;
use phux_protocol::v2::host::Computer;
use tokio::net::UnixStream;
use tokio_util::sync::CancellationToken;

use super::edge::Edge;
use super::guest::Frames;
use super::words::{Carry, ToServer};
use crate::audit::{self, Transport};
use crate::hub::way::{Pass, Reached, failed, not_linked, pass_on};
use crate::transport::UdsWriter;
use crate::transport::last::say_last;

/// A device whose connection goes on to another computer.
pub(super) struct Whose {
    /// Its record gives it nothing more.
    pub(super) cut: CancellationToken,
    pub(super) came: (Transport, Option<IpAddr>),
}

impl Edge {
    /// Take it there, if whoever it is of is still here. Else it is closed.
    pub(super) fn carries(&self, asked: Carry, fd: OwnedFd) {
        let whose = asked.guest.map(|guest| self.whose(guest));
        if matches!(whose, Some(None)) {
            tracing::info!(guest = asked.guest, "a device left before it got further");
            return;
        }
        let edge = self.clone();
        tokio::task::spawn_local(async move {
            if let Err(error) = edge.carry(asked, whose.flatten(), fd).await {
                tracing::error!(%error, "a connection to another computer is lost");
            }
        });
    }

    async fn carry(&self, asked: Carry, whose: Option<Whose>, fd: OwnedFd) -> std::io::Result<()> {
        let here = std::os::unix::net::UnixStream::from(fd);
        here.set_nonblocking(true)?;
        let here = UnixStream::from_std(here)?;
        // A device's comes from this process.
        let pid = match whose {
            Some(_) => None,
            None => here.peer_cred()?.pid(),
        };
        let (from, into) = here.into_split();
        let reader = Frames::behind(from, &asked.had);
        let ask = To {
            request_id: asked.request,
            computer: asked.to,
        };
        let goes = self.goes(
            &ask,
            asked.within,
            pid,
            whose.as_ref(),
            (reader, into.into()),
        );
        match &whose {
            None => goes.await,
            Some(whose) => tokio::select! {
                () = goes => {}
                () = whose.cut.cancelled() => {
                    tracing::info!("a way ended with the record of its device");
                }
            },
        }
        Ok(())
    }

    async fn goes(
        &self,
        ask: &To,
        within: Option<Vec<String>>,
        pid: Option<i32>,
        whose: Option<&Whose>,
        (mut reader, to): (Frames, UdsWriter),
    ) {
        let ways = &self.0.ways;
        let opened = async {
            let pass = match within {
                None => Pass::Whole,
                Some(words) if words.is_empty() => return Err(not_linked(&ask.computer)),
                Some(words) => Pass::Within(words),
            };
            let counted = ways.count(pid)?;
            Ok::<_, String>((pass, counted, ways.dial(&ask.computer).await?))
        };
        match opened.await {
            Ok((pass, _counted, there)) => {
                pass_on(&self.reached(), ways, &pass, ask, (reader, to), there).await;
            }
            Err(why) => {
                if let Some((transport, Some(from))) = whose.map(|whose| whose.came) {
                    audit::refused(transport, from, "computer");
                }
                say_last(to, &mut reader, failed(Some(ask.request_id), why)).await;
            }
        }
    }

    /// Tells the server which host a computer is.
    fn reached(&self) -> Reached {
        let edge = self.clone();
        Rc::new(move |computer, host| {
            let reached = computer.to_owned();
            let edge = edge.clone();
            tokio::task::spawn_local(async move {
                edge.say(&ToServer::Reached { reached, host }).await;
            });
        })
    }

    /// Say what runs on the linked computers, once they have answered.
    pub(super) fn says_computers(&self, ask: u64) {
        let edge = self.clone();
        tokio::task::spawn_local(async move {
            let answer = match edge.0.links.list(&edge.reached()).await {
                Ok(computers) => fitting(ask, computers),
                Err(why) => ToServer::Computers {
                    ask,
                    computers: Vec::new(),
                    why: Some(why),
                },
            };
            edge.say(&answer).await;
        });
    }

    /// Do what the config says now about other computers, and say whether.
    pub(super) async fn follows(&self, ask: u64) {
        let why = self.0.links.follow().err();
        let config = why.is_none();
        self.say(&ToServer::Config { ask, config, why }).await;
    }
}

/// The answer, in a line. What doesn't fit is left out from the computers that
/// have the most, and that is said of them.
pub(super) fn fitting(ask: u64, mut computers: Vec<Computer>) -> ToServer {
    loop {
        let answer = ToServer::Computers {
            ask,
            computers: computers.clone(),
            why: None,
        };
        let size = |one: &Computer| {
            let view = one.view.as_ref()?;
            serde_json::to_vec(view).ok().map(|view| view.len())
        };
        let most = computers.iter_mut().max_by_key(|one| size(one));
        match most {
            Some(most) if most.view.is_some() && answer.line().is_none() => {
                most.view = None;
                most.why = Some("there is too much to list".to_owned());
            }
            _ if answer.line().is_none() => {
                return ToServer::Computers {
                    ask,
                    computers: Vec::new(),
                    why: Some("too many computers are linked to list them".to_owned()),
                };
            }
            _ => return answer,
        }
    }
}
