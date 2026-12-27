/// Server-assigned client id, monotonic from 1, used only for routing
/// inside [`super::ServerState`] (not the wire `ClientId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u64);
