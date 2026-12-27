//! Idempotent creates (ADR-0126): a keyed
//! `SPAWN_RESOURCE` and a token-bearing `phux.session.create/v1`, on the
//! shared dedupe record.
//!
//! The spawn binds its key in the step that registers the resource, before
//! any await, so no repeat sees the resource unbound. A same-payload repeat
//! answers the resource marked replayed and runs nothing; another payload is
//! `IDEMPOTENCY_CONFLICT`; a failed spawn binds nothing. Satellite-addressed
//! spawns are deduped by the satellite.

#[cfg(test)]
mod tests {
    use super::*;

    fn keyed(command: &str) -> SpawnRequest {
        SpawnRequest {
            launch: crate::runtime::spawn::SpawnLaunch::for_test(Some(vec![command.to_owned()])),
            satellite: None,
            resource: Some(Box::new(
                phux_protocol::wire::frame::SpawnResource::default()
                    .with_idempotency_key(IdempotencyKey::new([4; 16])),
            )),
            decodes: phux_protocol::caps::ResourceKindSet::LEGACY,
        }
    }

    #[test]
    fn the_digest_ignores_the_key_and_covers_the_payload() {
        let mut other_key = keyed("/bin/cat");
        if let Some(resource) = other_key.resource.as_mut() {
            resource.idempotency_key = IdempotencyKey::new([5; 16]);
        }
        assert_eq!(spawn_digest(&keyed("/bin/cat")), spawn_digest(&other_key));
        assert_ne!(
            spawn_digest(&keyed("/bin/cat")),
            spawn_digest(&keyed("/bin/sh"))
        );
    }

    #[test]
    fn a_satellite_spawn_is_not_evaluated_here() {
        let mut request = keyed("/bin/cat");
        assert!(local_spawn_key(&request).is_some());
        request.satellite = Some(phux_protocol::ids::SatelliteHost::new("devbox"));
        assert!(local_spawn_key(&request).is_none());
    }

    #[test]
    fn a_replay_carries_the_instance_only_when_the_spawn_bound_one() {
        let instance = phux_protocol::ids::ServerInstance::new([6; 16]);
        let outcome = CachedOutcome::Spawn {
            id: WireResourceId::local(3),
            instance,
        };
        assert_eq!(
            replayed(&outcome, false),
            SpawnResult::Replayed {
                id: WireResourceId::local(3),
                instance: None
            }
        );
        assert_eq!(
            replayed(&outcome, true),
            SpawnResult::Replayed {
                id: WireResourceId::local(3),
                instance: Some(instance)
            }
        );
    }

    #[test]
    fn request_tokens_parse_as_uuids() {
        assert_eq!(
            uuid_bytes("11111111-1111-4111-8111-111111111111").map(|b| b[0]),
            Some(0x11)
        );
        assert!(uuid_bytes("not-a-uuid").is_none());
    }

    /// A repeat behind an owner that never resolves is refused once the
    /// bound passes, instead of holding its connection's read loop.
    #[tokio::test]
    async fn a_repeat_behind_a_stalled_owner_is_refused_after_the_bound() {
        let state = SharedState::new();
        let request = keyed("/bin/cat");
        let dedupe = state.with(|s| s.operation_dedupe().clone());
        let key = spawn_key(IdempotencyKey::new([4; 16]).expect("non-zero key"));
        let Claim::Owner = dedupe.claim_at(
            key,
            spawn_digest(&request),
            Instant::now(),
            crate::runtime::operation_dedupe::join_outcome,
        ) else {
            panic!("the stalled owner admits first");
        };
        let _stalled = OperationClaim::new(dedupe, key);
        let SpawnAdmission::Answer(SpawnResult::Err(SpawnError::SpawnFailed(message))) =
            admit_keyed_spawn(&state, &request, Duration::from_millis(20)).await
        else {
            panic!("the repeat is refused, not admitted");
        };
        assert!(message.contains("in flight"), "{message}");
    }
}
