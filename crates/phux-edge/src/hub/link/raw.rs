//! A connection to a satellite on which this server says nothing itself.

use super::net_conn::NotReached;
use super::{
    DialSpec, HubEntry, LINK_KEEPALIVE_INTERVAL, NetLinkReader, NetLinkTransport, NetLinkWriter,
    SatelliteHost, plan_link, read_link_token, send_bounded,
};

/// Dial `host` under the same rules as its link, or use the connection that it
/// opened itself, and say nothing.
pub async fn dial_raw(
    transport: &NetLinkTransport,
    host: &SatelliteHost,
    entry: &HubEntry,
) -> Result<(RawReader, RawWriter), NotReached> {
    let spec = plan_link(entry).map_err(|why| why.to_string())?;
    let token = read_link_token(spec.token_file())?;
    let conn = match spec {
        DialSpec::Inbound => transport.open_inbound(host).await?,
        _ => transport.dial(host, &spec, token).await?,
    };
    let (reader, writer) = conn.into_parts();
    let mut alive = tokio::time::interval(LINK_KEEPALIVE_INTERVAL);
    alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    Ok((RawReader(reader), RawWriter { writer, alive }))
}

/// What comes in, a whole frame at a time.
#[derive(Debug)]
pub struct RawReader(NetLinkReader);

impl RawReader {
    /// The next whole frame, or why there is none.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.0.recv_frame().await
    }

    /// That the server there does not let this one in, once it hung up for
    /// that. Over the other transports the dial says so.
    pub fn refusal(&self) -> Option<String> {
        self.0.refusal()
    }
}

/// Dropping it says that nothing more is sent.
#[derive(Debug)]
pub struct RawWriter {
    writer: NetLinkWriter,
    alive: tokio::time::Interval,
}

impl RawWriter {
    /// Send one whole frame.
    pub async fn send(&mut self, frame: &[u8]) -> Result<(), String> {
        send_bounded(&mut self.writer, frame).await
    }

    /// The next time to ask whether the other end is still there. Can be
    /// dropped while it waits.
    pub async fn due(&mut self) {
        self.alive.tick().await;
    }

    /// Ask it.
    pub async fn keep_alive(&mut self) -> Result<(), String> {
        self.writer.keepalive().await
    }
}
