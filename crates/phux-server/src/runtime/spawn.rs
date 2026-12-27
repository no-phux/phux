//! `SPAWN_RESOURCE` routing: the host reads the requested kind once and hands
//! the whole request to that kind's app, which validates and answers it.

pub(crate) mod agent_session;
mod document;
mod producer;
pub(crate) mod terminal;

#[cfg(test)]
impl SpawnLaunch {
    /// `command` in the default group, everything else unset.
    pub(crate) const fn for_test(command: Option<Vec<String>>) -> Self {
        Self {
            group: crate::state::DEFAULT_GROUP_ID,
            command,
            cwd: None,
            env: None,
            term: None,
            owner_terminal: None,
            agent_session: None,
            initial_size: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceKind;
    use phux_protocol::wire::frame::SpawnResult;

    use super::*;

    fn request(kind: ResourceKind) -> SpawnRequest {
        SpawnRequest {
            launch: SpawnLaunch::for_test(None),
            satellite: None,
            resource: Some(Box::new(SpawnResource {
                kind,
                ..SpawnResource::default()
            })),
            decodes: ResourceKindSet::LEGACY,
        }
    }

    async fn reply(kind: ResourceKind, profile: Option<BootstrapProfile>) -> FrameKind {
        reply_to(request(kind), profile).await
    }

    /// The first reply `dispatch_spawn` sends for `request` on a connection
    /// that negotiated `profile`.
    async fn reply_to(request: SpawnRequest, profile: Option<BootstrapProfile>) -> FrameKind {
        reply_in(&SharedState::new(), request, profile).await
    }

    /// [`reply_to`] against `state`.
    async fn reply_in(
        state: &SharedState,
        request: SpawnRequest,
        profile: Option<BootstrapProfile>,
    ) -> FrameKind {
        let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(8);
        let token = CancellationToken::new();
        let mut pumps = JoinSet::new();
        dispatch_spawn(
            state,
            ClientId(1),
            7,
            request,
            SpawnConnection {
                out_tx: &out_tx,
                profile,
                limits: BootstrapLimits::default(),
                root_token: &token,
                connection_token: &token,
                output_pumps: &mut pumps,
                defer_subscription: false,
            },
        )
        .await;
        let Some(Outbound::Frame(frame)) = out_rx.recv().await else {
            panic!("dispatch_spawn always answers");
        };
        frame
    }

    fn refusal(frame: FrameKind) -> SpawnError {
        let FrameKind::ResourceSpawned {
            request_id: 7,
            result: SpawnResult::Err(error),
        } = frame
        else {
            panic!("a typed refusal: {frame:?}");
        };
        error
    }

    #[tokio::test]
    async fn process_is_never_a_legacy_spawn() {
        for profile in [None, Some(BootstrapProfile::SynthesizedVtRaw)] {
            assert_eq!(
                refusal(reply(ResourceKind::Process, profile).await),
                SpawnError::UnsupportedKind
            );
        }
    }

    /// With no Terminal profile only a kind whose stream needs one is
    /// refused `CODEC_UNAVAILABLE`; every other kind reaches its app, and an
    /// unknown kind is still refused as unknown.
    #[tokio::test]
    async fn no_profile_refuses_only_a_kind_that_needs_one() {
        let FrameKind::Error {
            request_id: Some(7),
            code: ErrorCode::CodecUnavailable,
            message,
        } = reply(ResourceKind::Terminal, None).await
        else {
            panic!("CODEC_UNAVAILABLE for a Terminal");
        };
        assert_eq!(message, crate::runtime::apps::NO_TERMINAL_PROFILE);
        let SpawnError::SpawnFailed(agent) = refusal(reply(ResourceKind::AgentSession, None).await)
        else {
            panic!("the agent session app refuses");
        };
        assert!(agent.contains("agent session"), "{agent}");
        for kind in [
            ResourceKind::AccessibilityTree,
            ResourceKind::PixelSurface,
            ResourceKind::Document,
        ] {
            let SpawnError::SpawnFailed(document) = refusal(reply(kind, None).await) else {
                panic!("the document app refuses {kind:?}");
            };
            assert!(document.contains("producer observes"), "{document}");
        }
        assert_eq!(
            refusal(reply(ResourceKind::Unknown { tag: 99 }, None).await),
            SpawnError::UnsupportedKind
        );
    }

    /// A document's spawner becomes its producer, so only a connection that
    /// may publish (the Unix socket or localhost) opens one: an unstamped
    /// or remote one is refused before the parent is looked up.
    #[tokio::test]
    async fn only_a_connection_that_may_publish_opens_a_document() {
        use phux_protocol::policy::TransportType;
        let profile = Some(BootstrapProfile::SynthesizedVtRaw);
        for transport in [
            None,
            Some(TransportType::Quic),
            Some(TransportType::WebSocket),
        ] {
            let state = SharedState::new();
            if let Some(transport) = transport {
                let peer = phux_protocol::policy::PeerIdentity {
                    transport,
                    ..crate::runtime::test_support::owner_peer()
                };
                state.with_mut(|s| s.clients_mut().set_peer_identity(ClientId(1), peer));
            }
            let SpawnError::SpawnFailed(message) =
                refusal(reply_in(&state, document_request(), profile).await)
            else {
                panic!("{transport:?} opened a document");
            };
            assert!(message.contains("local owner connection"), "{message}");
        }
        let state = SharedState::new();
        state.with_mut(|s| {
            s.clients_mut()
                .set_peer_identity(ClientId(1), crate::runtime::test_support::owner_peer());
        });
        assert_eq!(
            refusal(reply_in(&state, document_request(), profile).await),
            SpawnError::ParentNotFound,
            "the owner's socket reaches the parent lookup"
        );
    }

    fn document_request() -> SpawnRequest {
        let mut request = request(ResourceKind::Document);
        request.resource = Some(Box::new(SpawnResource::document(
            WireResourceId::local(3),
            "text/plain",
            None,
        )));
        request
    }

    /// With a profile a Terminal reaches its own app, which refuses a parent.
    #[tokio::test]
    async fn a_terminal_reaches_its_app_and_refuses_a_parent() {
        let profile = Some(BootstrapProfile::SynthesizedVtRaw);
        let mut terminal = request(ResourceKind::Terminal);
        if let Some(resource) = terminal.resource.as_mut() {
            resource.parent = Some(WireResourceId::local(3));
        }
        let frame = reply_to(terminal, profile).await;
        assert_eq!(refusal(frame), SpawnError::ParentKindMismatch);
    }
}
