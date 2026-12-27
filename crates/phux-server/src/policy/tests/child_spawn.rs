// Spawning a document kind beside a Terminal: the same parent rows as an
// agent session, so a scoped or delegated grant is not refused by default.

/// A surface beside `parent` that declares `control`.
fn controlled_surface(parent: &WireResourceId, control: ControlClass) -> SpawnResource {
    SpawnResource {
        kind: phux_protocol::ids::ResourceKind::PixelSurface,
        control: Some(control),
        ..SpawnResource::agent_session(parent.clone(), "display")
    }
}
