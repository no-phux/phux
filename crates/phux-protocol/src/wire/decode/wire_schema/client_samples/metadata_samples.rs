// The metadata frames, in both scopes.

fn metadata_samples() -> Vec<FrameKind> {
    let key = "phux.tags/v1".to_owned();
    let set = |scope| FrameKind::SetMetadata {
        request_id: 1,
        scope,
        key: key.clone(),
        value: b"[]".to_vec(),
    };
    vec![
        set(Scope::Global),
        set(Scope::Resource(terminal())),
        FrameKind::GetMetadata {
            request_id: 1,
            scope: Scope::Global,
            key: key.clone(),
        },
        FrameKind::DeleteMetadata {
            request_id: 1,
            scope: Scope::Global,
            key: key.clone(),
        },
        FrameKind::ListMetadata {
            request_id: 1,
            scope: Scope::Global,
        },
        FrameKind::SubscribeMetadata {
            scope: Scope::Global,
            key,
        },
    ]
}
