//! A way in for one attach, that the owner opens from here:
//! `phux attach --ssh`.

use phux_protocol::v2::host::one_attach::{Asked, Opened};
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::listeners::Outside;
use super::machine::{Answered, json, refused};
use crate::audit::Transport;
use crate::runtime::one_attach;

/// `client` asks it.
pub(super) fn open(host: &Host, client: u32, asked: &Asked) -> Answered {
    let (may, outside) = host.with(|server, _| {
        let may = server.clients.get(&client).is_some_and(|one| {
            // One that came through the bridge of `ssh` is at the socket too,
            // and so is a guest whom a linked computer passed on.
            let is_here = matches!(one.actor.transport, Transport::Local | Transport::Ssh);
            is_here && one.rights.is_owners()
        });
        (may, server.outside.clone())
    });
    if !may {
        return Err(refused(
            "only its owner opens a way in, on that computer or through one it is linked to",
        ));
    }
    let outside = outside.ok_or_else(|| {
        refused(
            "nobody else can connect until the config there is mended; its log says what is wrong",
        )
    })?;
    if outside.listening.is_local() {
        return Err(refused(
            "nobody else is let in there: `[policy] mode = \"paired\"` in its config lets paired devices in",
        ));
    }
    let stop: CancellationToken = outside.stop.child_token();
    let home = Outside { stop, ..outside };
    let door = one_attach::open(home, asked.port_range, asked.linger_secs)
        .map_err(|why| refused(why.to_string()))?;
    json(&Opened {
        transport: "quic".to_owned(),
        port: door.port,
        cert_fingerprint: door.cert_fingerprint,
        token: door.token,
        credential_id: door.credential_id,
        linger_secs: door.linger_secs,
    })
}
