//! What a name is on a 2.0 server, for those who look before they connect.

use std::path::Path;

use phux_client::blocks::LinkError;
use phux_protocol::wire::frame::ErrorCode;

use super::aim::read;
use super::{Refusal, Two, codes, reach};

/// Ask the server on `socket`. `None` when it is no 2.0 server.
async fn ask(socket: &Path) -> Result<Option<Two>, Refusal> {
    Ok(reach(socket).await?.map(|link| Two {
        link,
        json: false,
        socket: socket.to_owned(),
    }))
}

/// Whether a session, a tab or a block there has this name.
pub(crate) async fn names(text: &str, socket: &Path) -> Result<Option<bool>, Refusal> {
    let mut two = match ask(socket).await {
        Ok(Some(two)) => two,
        Ok(None) => return Ok(None),
        // Nothing runs here, so nothing here has that name.
        Err(why) if why.err.code == codes::NO_SERVER => return Ok(Some(false)),
        Err(why) => return Err(why),
    };
    if two.session(text).await?.is_some() {
        return Ok(Some(true));
    }
    let Ok(said) = read(text) else {
        return Ok(Some(false));
    };
    Ok(Some(match two.link.resolve(&said).await {
        Ok(found) => !found.is_empty(),
        Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => false,
        // It is known here, and is a tab.
        Err(LinkError::Refused(no)) if no.code == ErrorCode::InvalidCommand => true,
        Err(why) => return Err(why.into()),
    }))
}

/// The session that has what `target` means.
pub(crate) async fn session_of(target: &str, socket: &Path) -> Result<Option<String>, Refusal> {
    let Some(mut two) = ask(socket).await? else {
        return Ok(None);
    };
    let found = two.block(target).await?;
    let host = two.link.host().await?;
    let mut lines = host.sessions.into_iter();
    Ok(lines
        .find(|line| line.session.key == found.session)
        .map(|line| line.session.name.clone()))
}
