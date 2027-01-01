//! Reading frames from a network link, and the split reader and writer halves.

use super::{
    NetLinkReader, NetLinkWriter, framing_loss_reason, read_length_prefixed, ssh_exit_reason,
    ws_idle_error,
};

impl NetLinkWriter {
    /// Put one complete encoded frame on the wire.
    pub(super) async fn send_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        match self {
            Self::Quic { send, .. } => tokio::io::AsyncWriteExt::write_all(send, frame)
                .await
                .map_err(|err| format!("write to satellite: {err}")),
            Self::Ws { sink, .. } => futures_util::SinkExt::send(
                sink,
                tokio_tungstenite::tungstenite::Message::Binary(frame.to_vec().into()),
            )
            .await
            .map_err(|err| format!("write to satellite: {err}")),
            Self::Ssh { stdin } => tokio::io::AsyncWriteExt::write_all(stdin, frame)
                .await
                .map_err(|err| format!("write to ssh transport: {err}")),
        }
    }

    /// Liveness probe on the keepalive tick. WS pings and enforces
    /// [`LINK_IDLE_TIMEOUT`]; QUIC and SSH are no-ops (their transports
    /// surface idle as a read error). `Err` tears the link down.
    pub(super) async fn keepalive(&mut self) -> Result<(), String> {
        match self {
            Self::Quic { .. } | Self::Ssh { .. } => Ok(()),
            Self::Ws {
                sink, last_inbound, ..
            } => {
                let idle_for = last_inbound
                    .lock()
                    .map_err(|_| "satellite liveness clock poisoned".to_owned())?
                    .elapsed();
                if let Some(reason) = ws_idle_error(idle_for) {
                    return Err(reason);
                }
                futures_util::SinkExt::send(
                    sink,
                    tokio_tungstenite::tungstenite::Message::Ping(Vec::new().into()),
                )
                .await
                .map_err(|err| format!("keepalive ping to satellite: {err}"))
            }
        }
    }
}

impl NetLinkReader {
    /// That the server there took this one's key or token for none of its own,
    /// once it hung up for that.
    pub(super) fn refusal(&self) -> Option<String> {
        let Self::Quic { connection, .. } = self else {
            return None;
        };
        let why = phux_dial::quic::close_error(&connection.close_reason()?);
        matches!(why, phux_dial::DialError::AuthRefused(_)).then(|| why.to_string())
    }

    /// The next complete frame.
    pub(super) async fn recv_frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        match self {
            Self::Quic { recv, buf, .. } => read_length_prefixed(recv, buf, "satellite").await,
            Self::Ws {
                stream,
                last_inbound,
            } => loop {
                match futures_util::StreamExt::next(stream).await {
                    None => return Ok(None),
                    Some(Ok(message)) => {
                        *last_inbound
                            .lock()
                            .map_err(|_| "satellite liveness clock poisoned".to_owned())? =
                            std::time::Instant::now();
                        match message {
                            tokio_tungstenite::tungstenite::Message::Close(_) => return Ok(None),
                            tokio_tungstenite::tungstenite::Message::Binary(data) => {
                                if let Err(violation) =
                                    phux_protocol::wire::framing::check_frame(&data)
                                {
                                    return Err(framing_loss_reason(violation));
                                }
                                return Ok(Some(data.to_vec()));
                            }
                            _ => {}
                        }
                    }
                    Some(Err(err)) => return Err(format!("connection error: {err}")),
                }
            },
            Self::Ssh {
                child,
                stdout,
                stderr_reader,
                buf,
            } => match read_length_prefixed(stdout, buf, "ssh transport").await {
                Ok(None) => Err(ssh_exit_reason(child, stderr_reader).await),
                other => other,
            },
        }
    }
}
