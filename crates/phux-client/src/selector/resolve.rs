use phux_protocol::ids::ResourceId;

#[cfg(doc)]
use super::{parse, resolve_agent};

/// Render a wire id as the canonical direct selector (`@N` or `host/@N`),
/// which round-trips through [`parse`].
#[must_use]
pub fn format_terminal_id(id: &ResourceId) -> String {
    match id {
        ResourceId::Local { id } => format!("@{id}"),
        ResourceId::Satellite { host, id } => format!("{}/@{id}", host.as_str()),
    }
}
