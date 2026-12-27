//! Running the execution effects a commit leaves behind: launch and terminate.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TerminalTarget;
    use phux_core::{
        Actor, ExecState, ExitOutcome, ExitPolicy, Outcome, SessionLifetime, TerminalLaunch,
    };

    #[tokio::test]
    async fn terminate_detached_respects_activation_and_reports_unknown_exit_status() {
        let state = SharedState::new();
        let gone = ProcIdentity {
            pid: 0,
            pgid: 0,
            start_raw: 0,
            boot_id: crate::reconcile::boot_id().unwrap(),
        };
        let token = state.with_mut(|s| {
            let (_, id) = s
                .create_terminal(
                    TerminalTarget::NewSession {
                        name: "detached",
                        lifetime: SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .unwrap();
            let token = s.activation_token(id).unwrap();
            s.activation_started(token, Some(gone));
            token
        });
        let activation = || {
            state.with(|s| {
                s.org()
                    .resource(&token.resource)
                    .unwrap()
                    .activation
                    .clone()
                    .unwrap()
            })
        };

        let first = activation();
        terminate_detached(
            state.clone(),
            ActivationToken {
                activation: first.id.next(),
                ..token
            },
            TerminateMode::Force,
            gone,
        )
        .await;
        assert_eq!(activation(), first);

        terminate_detached(state.clone(), token, TerminateMode::Force, gone).await;
        let ended = activation();
        assert_eq!(ended.state, ExecState::Completed);
        assert_eq!(ended.outcome, Some(Outcome::Exit(ExitOutcome::UNKNOWN)));
    }

    #[test]
    fn generic_launch_failure_is_retained_and_fenced_before_retry() {
        let state = SharedState::new();
        let token = state.with_mut(|s| {
            let (_, id) = s
                .create_terminal(
                    TerminalTarget::NewSession {
                        name: "failure",
                        lifetime: SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .unwrap();
            s.activation_token(id).unwrap()
        });
        let store = crate::org_store::MemOrgStore::default();
        let failure = store.fail_commits();
        failure.store(true, std::sync::atomic::Ordering::Relaxed);
        state.with_mut(|s| s.set_org_store(Box::new(store)));
        fail_launch(&state, token);
        state.with(|s| {
            assert!(s.activation_persistence_pending(token.resource));
            assert_eq!(
                s.org()
                    .resource(&token.resource)
                    .unwrap()
                    .activation
                    .as_ref()
                    .unwrap()
                    .state,
                ExecState::Starting
            );
        });
        failure.store(false, std::sync::atomic::Ordering::Relaxed);
        state.with_mut(|s| {
            s.retry_activation_reports();
            assert!(!s.has_pending_activation_reports());
            let record = s.org().resource(&token.resource).unwrap().clone();
            assert_eq!(record.activation.as_ref().unwrap().state, ExecState::Failed);
            s.commit(
                phux_core::Op::ResourceRelaunch {
                    resource: token.resource,
                    expected: record.revision,
                    launch: None,
                },
                &Actor::owner(),
            )
            .unwrap();
        });
        let replacement = state.with(|s| s.org().resource(&token.resource).unwrap().clone());
        fail_launch(&state, token);
        state.with(|s| assert_eq!(s.org().resource(&token.resource), Some(&replacement)));
    }
}
