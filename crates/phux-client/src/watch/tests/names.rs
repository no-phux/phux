//! Every event a server can send has its own stable `event` name.

use phux_protocol::ids::{ActivationId, ResourceKey, Revision, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, ExecState, Outcome};

use crate::watch::{WatchEvent, };

fn session() -> SessionKey {
    SessionKey::new([1; 16]).expect("non-zero")
}

fn resource() -> ResourceKey {
    ResourceKey::new([2; 16]).expect("non-zero")
}
