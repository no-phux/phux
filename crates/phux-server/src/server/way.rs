//! Gives a client its way to a computer that this server has linked, and takes
//! it back with the record that it came on. See [`crate::hub::way`].

use std::rc::Rc;

use phux_protocol::v2::client::To;
use tokio::sync::oneshot;

use super::host::Host;
use super::listeners::{Visit, Who, pid_of, refused};
use super::rights::Rights;
use super::socket::say_last;
use super::watch::Passing;
use super::within;
use crate::auth::ConnectionIdentity;
pub(super) use crate::hub::way::Ways;
use crate::hub::way::{Pass, Reached, failed, not_linked, pass_on};
use crate::policy::{Revocation, WatchedConnection};
use crate::transport::{FrameReader, FrameWriter};

/// Tells the server which host a computer is.
pub(super) fn reached(host: &Host) -> Reached {
    let host = host.clone();
    Rc::new(move |computer, key| host.with(|server, _| server.reached(computer, key)))
}

/// What is said of the client there.
fn pass(host: &Host, who: &Who, computer: &str) -> Result<Pass, String> {
    let is_owners =
        host.with(|server, _| Rights::new(&who.grant, false, &server.known).is_owners());
    if is_owners {
        return Ok(Pass::Whole);
    }
    within::words(&who.grant, computer)
        .map(Pass::Within)
        .ok_or_else(|| not_linked(computer))
}

/// The way of a paired device, which ends with its record.
struct Watched<'a> {
    host: &'a Host,
    client: u32,
    ends: oneshot::Receiver<Revocation>,
    _visit: Option<Visit>,
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.host
            .with(|server, _| server.passing.remove(&self.client));
    }
}

impl<'a> Watched<'a> {
    /// `None` for the owner's own program.
    fn new(host: &'a Host, who: Who, identity: &ConnectionIdentity) -> Option<Self> {
        let Who { grant, bearer, .. } = who;
        if grant.is_owner() && bearer.is_none() {
            return None;
        }
        let (cut, ends) = oneshot::channel();
        let client = host.with(|server, _| {
            server.last_client += 1;
            let client = server.last_client;
            let proof = WatchedConnection { grant, bearer };
            server.passing.insert(client, Passing { proof, ends: cut });
            server.comes.notify_one();
            client
        });
        Some(Self {
            host,
            client,
            ends,
            _visit: Visit::begins(client, identity),
        })
    }

    async fn ended(watched: Option<&mut Self>) -> Revocation {
        match watched {
            Some(watched) => match (&mut watched.ends).await {
                Ok(why) => why,
                Err(_) => std::future::pending().await,
            },
            None => std::future::pending().await,
        }
    }
}

/// Give the client its way, and carry it until either end goes.
pub(super) async fn carry<R: FrameReader, W: FrameWriter>(
    host: &Host,
    ways: Rc<Ways>,
    identity: &ConnectionIdentity,
    who: Who,
    ask: To,
    mut reader: R,
    to: W,
) {
    let opened = async {
        let pass = pass(host, &who, &ask.computer)?;
        let counted = ways.count(pid_of(identity))?;
        Ok::<_, String>((pass, counted, ways.dial(&ask.computer).await?))
    };
    let (pass, _counted, there) = match opened.await {
        Ok(opened) => opened,
        Err(why) => {
            refused(identity, "computer");
            return say_last(to, &mut reader, failed(Some(ask.request_id), why)).await;
        }
    };
    let mut watched = Watched::new(host, who, identity);
    let reached = reached(host);
    tokio::select! {
        () = pass_on(&reached, &ways, &pass, &ask, (reader, to), there) => {}
        why = Watched::ended(watched.as_mut()) => {
            tracing::info!(?why, "a way ended with the record of its device");
        }
    }
}
