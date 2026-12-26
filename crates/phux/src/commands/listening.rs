//! Where the server on a socket is reached from elsewhere, whichever protocol it
//! speaks.

use std::path::Path;

use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_protocol::wire::RemoteListenersReport;

/// What a server that answers says of itself.
#[derive(Debug)]
pub(crate) struct Listening {
    /// Which server it is; a restart makes it another one.
    pub(crate) server: Option<Vec<u8>>,
    /// What became of each listener. `None` when it does not say.
    pub(crate) report: Option<RemoteListenersReport>,
}

/// Ask the server on `socket`.
///
/// # Errors
///
/// It can't be reached, or it does not answer this.
pub(crate) async fn listening(socket: &Path) -> Result<Listening, AttachError> {
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket) {
        return two(socket).await;
    }
    let mut conn = Connection::connect(socket).await?;
    let server = conn.server_id().map(<[u8]>::to_vec);
    let view = phux_client::state::get_state_on(&mut conn).await?;
    let report = view.snapshot().listeners().cloned();
    Ok(Listening { server, report })
}

#[cfg(feature = "line2")]
async fn two(socket: &Path) -> Result<Listening, AttachError> {
    use phux_client::blocks::{Link, LinkError};
    use phux_protocol::v2::host::LISTENERS;

    let asked = async {
        let mut link = Link::connect(socket, "phux").await?;
        let server = Some(link.server().as_bytes().to_vec());
        let report = link.read_host(LISTENERS, &serde_json::json!({})).await?;
        let report = serde_json::from_value(report);
        let report = report.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        Ok(Listening { server, report })
    };
    asked.await.map_err(|why| match why {
        LinkError::Io(why) => AttachError::Io(why),
        LinkError::Refused(no) => AttachError::Refused(no.message),
        why => AttachError::Protocol(why.to_string()),
    })
}
