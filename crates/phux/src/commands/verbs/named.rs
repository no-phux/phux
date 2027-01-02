//! What a name is, for those who look before they connect.

use std::path::Path;

use phux_client::blocks::LinkError;
use phux_protocol::wire::frame::ErrorCode;

use super::aim::read;
use super::{Refusal, Server, codes, connect, no_session};

/// Ask the server on `socket`.
pub(super) async fn ask(socket: &Path) -> Result<Server, Refusal> {
    Ok(Server {
        link: connect(socket).await?,
        json: false,
        socket: socket.to_owned(),
        waits: false,
    })
}

/// Whether a session, a tab or a block there has this name.
pub(crate) async fn names(text: &str, socket: &Path) -> Result<bool, Refusal> {
    let mut server = match ask(socket).await {
        Ok(server) => server,
        // Nothing runs here, so nothing here has that name.
        Err(why) if why.err.code == codes::NO_SERVER => return Ok(false),
        Err(why) => return Err(why),
    };
    if server.session(text).await?.is_some() {
        return Ok(true);
    }
    let Ok(said) = read(text) else {
        return Ok(false);
    };
    Ok(match server.link.resolve(&said).await {
        Ok(found) => !found.is_empty(),
        Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => false,
        // It is known here, and is a tab.
        Err(LinkError::Refused(no)) if no.code == ErrorCode::InvalidCommand => true,
        Err(why) => return Err(why.into()),
    })
}

/// The session that has what `target` means.
pub(crate) async fn session_of(target: &str, socket: &Path) -> Result<String, Refusal> {
    let mut server = ask(socket).await?;
    let found = server.block(target).await?;
    let host = server.host().await?;
    let mut lines = host.sessions.into_iter();
    let held = lines.find(|line| line.session.key == found.session);
    held.map(|line| line.session.name.clone())
        .ok_or_else(|| no_session(target))
}
