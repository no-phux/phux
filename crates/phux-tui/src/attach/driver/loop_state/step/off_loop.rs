//! Background wake-ups, including the anchored portable-action deadline.
use super::sleep_until_or_pending;

pub(super) enum OffLoop {
    Job(crate::attach::jobs::JobDone),
    PeerReads(crate::attach::peer_arrangements::PeerReadDone),
    Agent(crate::attach::agent_forward::Due),
    Lua,
    Plugin,
    Hosts(Vec<phux_core::host_list::HostJson>),
}

pub(super) async fn next_off_loop(
    jobs: &crate::attach::jobs::Jobs,
    lua: &crate::lua::Owner,
    peers: Option<&mut crate::attach::peer_arrangements::PeerReader>,
    agent: Option<&crate::attach::agent_forward::AgentLink>,
    plugin_at: Option<tokio::time::Instant>,
    hosts: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<phux_core::host_list::HostJson>>,
) -> OffLoop {
    tokio::select! {
        biased;
        () = sleep_until_or_pending(plugin_at) => OffLoop::Plugin,
        done = jobs.next() => OffLoop::Job(done),
        done = crate::attach::peer_arrangements::next_done(peers) => OffLoop::PeerReads(done),
        due = crate::attach::agent_forward::next_due(agent) => OffLoop::Agent(due),
        () = lua.woken() => OffLoop::Lua,
        Some(hosts) = hosts.recv() => OffLoop::Hosts(hosts),
    }
}
