//! A way in for one attach, that whoever is here opens for themselves:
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
    let (is_here, outside) = host.with(|server, _| {
        let one = server.clients.get(&client);
        let from = one.map(|one| one.actor.transport);
        // One that came through the bridge of `ssh` is at the socket too.
        let is_here = matches!(from, Some(Transport::Local | Transport::Ssh));
        (is_here, server.outside.clone())
    });
    if !is_here {
        return Err(refused("only a program on that computer opens a way in"));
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
