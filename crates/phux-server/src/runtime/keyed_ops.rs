//! Keyed supervisory commands (`docs/protocol.md`): `KILL_RESOURCE`,
//! `KILL_RESOURCE_IF`, `KILL_RESOURCES`, and `SIGNAL_TERMINAL` with an
//! `operation_id`, on the shared dedupe record (ADR-0126).
//!
//! The first admission runs the command; a same-command repeat answers the
//! first result, so a lost reply never kills or signals twice. A different
//! command under the key is refused, and a failed command binds nothing.
//! Satellite targets are deduped by the satellite, except `KILL_RESOURCES`,
//! whose batch the hub admits whole and forwards per host under the key.

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::wire::frame::TerminalSignal;

    fn key(byte: u8) -> Option<IdempotencyKey> {
        IdempotencyKey::new([byte; 16])
    }

    fn kill(id: u32, byte: u8) -> Command {
        Command::KillResource {
            terminal_id: ResourceId::local(id),
            operation_id: key(byte),
        }
    }

    #[test]
    fn the_digest_ignores_the_key_and_covers_verb_and_target() {
        assert_eq!(digest(&kill(3, 1)), digest(&kill(3, 2)));
        assert_ne!(digest(&kill(3, 1)), digest(&kill(4, 1)));
        let signal = Command::SignalTerminal {
            terminal_id: ResourceId::local(3),
            signal: TerminalSignal::Kill,
            operation_id: key(1),
        };
        assert_ne!(
            digest(&kill(3, 1)),
            digest(&signal),
            "one namespace, two verbs"
        );
    }

    /// A failed command binds nothing: its key admits the next repeat.
    #[tokio::test]
    async fn a_refusal_releases_the_key_and_a_success_binds_it() {
        let state = SharedState::new();
        let KeyedAdmission::Owner(claim) = admit(&state, &kill(3, 7)).await else {
            panic!("the first admission owns the key");
        };
        settle(
            Some(claim),
            &CommandResult::error(ErrorCode::TerminalNotFound, "gone"),
        );
        let KeyedAdmission::Owner(claim) = admit(&state, &kill(3, 7)).await else {
            panic!("a refused command's repeat runs again");
        };
        settle(Some(claim), &CommandResult::Ok);
        assert!(matches!(
            admit(&state, &kill(3, 7)).await,
            KeyedAdmission::Answer(CommandResult::Ok)
        ));
    }

    /// A repeat behind an owner that never resolves is refused once the
    /// bound passes, instead of holding its connection's read loop.
    #[tokio::test]
    async fn a_repeat_behind_a_stalled_owner_is_refused_after_the_bound() {
        let state = SharedState::new();
        let KeyedAdmission::Owner(_stalled) = admit(&state, &kill(3, 8)).await else {
            panic!("the stalled owner admits first");
        };
        let KeyedAdmission::Answer(CommandResult::Error { code, message }) =
            admit_within(&state, &kill(3, 8), Duration::from_millis(20)).await
        else {
            panic!("the repeat is refused, not admitted");
        };
        assert_eq!(code, ErrorCode::ResourceExhausted);
        assert!(message.contains("in flight"), "{message}");
    }

    /// A satellite answer that omits a forwarded id, or names none on a
    /// failure, cannot make that id vanish: it is failed, and the batch does
    /// not bind.
    #[test]
    fn a_satellite_id_the_answer_does_not_mention_is_failed() {
        let host = SatelliteHost::new("up");
        let ids = [
            ResourceId::satellite("up", 3),
            ResourceId::satellite("up", 4),
            ResourceId::satellite("up", 5),
        ];
        let answer = CommandResult::OkWith(CommandValue::Json(
            r#"{"schema_version":1,"killed":["@3"],"not_found":[],
                "failed":[{"code":107,"message":"no id"}]}"#
                .to_owned(),
        ));
        let mut results = KillResults::default();
        results.merge_host(&host, &ids, &answer);
        assert_eq!(results.killed, ["up/@3"]);
        let failed: Vec<_> = results
            .failed
            .iter()
            .map(|entry| {
                (
                    entry["id"].as_str().map(str::to_owned),
                    entry["code"].clone(),
                )
            })
            .collect();
        assert_eq!(
            failed,
            [
                (
                    Some("up/@4".to_owned()),
                    ErrorCode::InternalError.as_wire().into()
                ),
                (
                    Some("up/@5".to_owned()),
                    ErrorCode::InternalError.as_wire().into()
                ),
            ]
        );
        assert!(!binds(&results.into_result()));
    }
}
