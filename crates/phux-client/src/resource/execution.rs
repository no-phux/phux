//! Poll an authority's durable level state. No live-handle rebinding or shell I/O.

use phux_protocol::api::{ExecutionObservation, ExecutionState};

pub(crate) fn observation(
    activation: phux_protocol::wire::frame::ActivationInfo,
) -> ExecutionObservation {
    use phux_protocol::{
        api::ExecutionOutcome,
        wire::frame::{ExecState, Outcome},
    };
    let state = match activation.state {
        ExecState::Starting => ExecutionState::Starting,
        ExecState::Running => ExecutionState::Running,
        ExecState::Stopping => ExecutionState::Stopping,
        ExecState::Completed => ExecutionState::Completed,
        ExecState::Failed => ExecutionState::Failed,
        ExecState::Lost => ExecutionState::Lost,
        ExecState::Abandoned => ExecutionState::Abandoned,
        ExecState::Unknown(_) => ExecutionState::Unknown,
    };
    let outcome = activation.outcome.map(|outcome| match outcome {
        Outcome::Exited(code) => ExecutionOutcome::Exited { code },
        Outcome::Signaled(signal) => ExecutionOutcome::Signaled { signal },
        _ => ExecutionOutcome::Unobserved,
    });
    ExecutionObservation {
        activation: activation.id.get(),
        instance: phux_protocol::ids::hex16(activation.instance.as_bytes()),
        state,
        outcome,
        diagnostic: activation.diagnostic,
        persistence_pending: activation.persistence_pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::{
        api::{ExecutionOutcome, ExecutionRef},
        caps::ServerFeatureExt,
        ids::hex16,
        wire::frame::{Command, FrameKind, SessionLifetime},
    };

    #[tokio::test]
    async fn an_exact_wait_redials_after_transport_loss() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("exec.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let mut org = crate::testkit::OrgFixture::new();
        let session = org.session("work", SessionLifetime::Persistent);
        let resource = org.ended_by_restart(session);
        let reference = ExecutionRef {
            authority: org.inventory().authority.to_string(),
            resource: resource.to_string(),
            activation: 1,
            instance: hex16(org.instance().as_bytes()),
        };
        let spec = crate::testkit::ScriptSpec::new()
            .organization(org)
            .server_features_ext(phux_protocol::caps::ServerFeatureExtSet::with(&[
                ServerFeatureExt::Organization,
                ServerFeatureExt::DurableResourceInspection,
            ]));
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            drop(stream);
            crate::testkit::ScriptedServer::accept(&listener, spec).await
        });
        let observed = result(
            &socket,
            &ExecutionResultRequest {
                execution: reference,
                timeout_secs: Some(5),
            },
        )
        .await
        .unwrap();
        assert_eq!(observed.status, ExecutionResultStatus::Observed);
        assert_eq!(
            observed.observation.unwrap().outcome,
            Some(ExecutionOutcome::Unobserved)
        );
        assert!(matches!(
            server.await.unwrap().as_slice(),
            [
                FrameKind::Hello { .. },
                FrameKind::Command {
                    command: Command::GetOrganization {
                        filter: phux_protocol::wire::frame::OrgFilter::Resource(key),
                        ..
                    },
                    ..
                }
            ] if *key == resource
        ));
    }

    #[test]
    fn only_the_exact_activation_can_report_an_exit() {
        let observed = ExecutionObservation {
            activation: 2,
            instance: hex16(&[2; 16]),
            state: ExecutionState::Completed,
            outcome: Some(ExecutionOutcome::Exited { code: 7 }),
            diagnostic: None,
            persistence_pending: false,
        };
        for (pin, instance, status) in [
            (1, [2; 16], ExecutionResultStatus::Superseded),
            (2, [1; 16], ExecutionResultStatus::Unavailable),
            (3, [2; 16], ExecutionResultStatus::Unavailable),
        ] {
            assert_eq!(
                classify(pin, instance, Some(observed.clone())),
                (status, None)
            );
        }
        assert_eq!(
            classify(2, [2; 16], Some(observed.clone())),
            (ExecutionResultStatus::Observed, Some(observed))
        );
    }

    #[test]
    fn read_eof_can_retry_but_permanent_denial_cannot() {
        use crate::attach::AttachError;
        assert!(retry_read(
            &OrgError::OutcomeUnknown { operation: None }.into()
        ));
        assert!(!retry_read(
            &OrgError::Attach(AttachError::Io(std::io::ErrorKind::PermissionDenied.into())).into()
        ));
    }
}
