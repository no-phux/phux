//! Bootstrapping a consumer onto an `AgentSession` stream: one atomic cut,
//! then live records.

/// The bootstrap frame run for one cut: BEGIN, the retained records in
/// chunks, then READY.
#[cfg(test)]
fn bootstrap_frames(
    terminal_id: &phux_protocol::ids::ResourceId,
    stream_id: phux_protocol::ids::StreamId,
    bootstrap_id: phux_protocol::ids::BootstrapId,
    cut: &AgentSessionBootstrap,
    limits: BootstrapLimits,
) -> impl Iterator<Item = FrameKind> {
    let ids = StreamIds {
        terminal_id: terminal_id.clone(),
        stream_id,
        bootstrap_id,
    };
    producer_stream::bootstrap_frames(cut, ids, limits)
}

mod live;

#[cfg(test)]
mod tests;
