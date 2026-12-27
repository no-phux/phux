//! Kind-owned stream capture and engine facts. Host command, spawn and
//! upgrade operation owners retain policy, registration and evidence.

pub(crate) mod agent_session;
pub(crate) mod agent_tracking;
mod context;
pub(crate) mod document;
pub(crate) mod mirror_demand;
mod process;
pub(crate) mod producer_stream;
mod stream_host;
pub(crate) mod terminal;

/// Every catalog kind maps to a core kind for dispatch.
const _: () = {
    let kinds = &phux_protocol::kinds::KINDS;
    let mut row = 0;
    while row < kinds.len() {
        assert!(crate::id_bridge::core_kind(kinds[row].kind).is_some());
        row += 1;
    }
};
