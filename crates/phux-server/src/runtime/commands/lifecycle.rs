//! Detach, shutdown, upgrade, and session creation.

#[cfg(test)]
mod tests {

    use std::sync::atomic::Ordering;

    use phux_core::{Actor, ExitOutcome, ExitPolicy, SessionLifetime, TerminalLaunch};
    use phux_protocol::wire::frame::Command;

    use super::super::routing::{CommandContext, handle_command};
    use crate::org_store::MemOrgStore;
    use crate::state::{ServerState, TerminalTarget};

    /// `SHUTDOWN` offers a still-pending activation report once more, then
    /// warns, before `shutting_down` makes later reports a silent no-op.
    #[test]
    fn shutdown_retries_a_pending_activation_report_and_warns() {
        let state = crate::state::SharedState::new();
        let client = state.with_mut(|s| {
            let store = MemOrgStore::default();
            let fail = store.fail_commits();
            s.set_org_store(Box::new(store));
            let (_, id) = s
                .create_terminal(
                    TerminalTarget::NewSession {
                        name: "kept",
                        lifetime: SessionLifetime::Persistent,
                    },
                    TerminalLaunch::default(),
                    ExitPolicy::Retain,
                    &Actor::owner(),
                )
                .expect("create");
            fail.store(true, Ordering::Relaxed);
            s.activation_ended(s.activation_token(id).unwrap(), ExitOutcome::UNKNOWN, true);
            assert!(
                s.has_pending_activation_reports(),
                "the refused end stays pending"
            );
            s.reset_executor_persist_attempts();
            let client = s.clients_mut().new_client_id();
            s.clients_mut()
                .set_peer_identity(client, crate::runtime::test_support::owner_peer());
            client
        });

        let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(4);
        let ctx = CommandContext::for_test(&state, client, &out_tx);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ((), log) = crate::runtime::test_support::with_info_log(|| {
            runtime.block_on(handle_command(&ctx, 1, Command::Shutdown));
        });
        out_rx.try_recv().expect("SHUTDOWN acks");

        assert_eq!(
            state.with(ServerState::executor_persist_attempts),
            1,
            "SHUTDOWN must offer the pending report once more"
        );
        assert!(
            log.contains(
                "shutdown with undurable lifecycle evidence or retirement; restart can only reconcile committed state"
            ),
            "{log}"
        );
        assert!(state.with(ServerState::shutting_down));
        assert!(state.with(ServerState::has_pending_activation_reports));
    }
}
