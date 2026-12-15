//! The hub mode this server publishes for `phux status`.

/// Global metadata key a hub publishes (`1`), so `phux status` reports the
/// running mode: a server promoted by a reload is a hub without `--hub` in
/// its argv. Server-owned; absent on a server that is not a hub.
pub const HUB_STATUS_KEY: &str = "phux.hub/v1";

/// Mark this server a hub in [`HUB_STATUS_KEY`].
pub(crate) fn publish_hub(state: &crate::state::SharedState) {
    use phux_protocol::wire::frame::Scope;
    state.with_mut(|s| drop(s.metadata_set(&Scope::Global, HUB_STATUS_KEY, b"1".to_vec())));
}
