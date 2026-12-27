//! Holds client frames while an upgrade is between its capture and the exec.
//!
//! What a client asks for in that window could be answered and then lost
//! with this image. A held frame is dispatched when the upgrade is called
//! off, and dies unanswered with its connection when the exec happens, which
//! the client already treats as an unknown outcome.

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_closed_gate_holds_until_its_guard_drops() {
        let gate = Gate::default();
        gate.passed().await;
        let closed = gate.close();
        assert!(closed.is_some());
        assert!(gate.close().is_none(), "one upgrade at a time");
        let wait = std::time::Duration::from_secs(60);
        assert!(tokio::time::timeout(wait, gate.passed()).await.is_err());
        drop(closed);
        gate.passed().await;
        assert!(gate.close().is_some());
    }

    /// A connection keeps the gate it started with, so one opened long before
    /// the upgrade is held by it all the same, and loses nothing.
    #[tokio::test(flavor = "current_thread")]
    async fn an_open_connection_is_held_and_then_answered() {
        use crate::runtime::connections::handle_client;
        use crate::runtime::test_support::{Feed, Wire, encode, hello, local, owner_peer};
        use crate::state::{ClientId, SharedState};
        use phux_protocol::policy::TransportType;
        use phux_protocol::wire::frame::FrameKind;

        async fn settle() {
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
        }

        local(async {
            let (state, client) = (SharedState::new(), ClientId(3));
            state.with_mut(|s| s.clients_mut().set_peer_identity(client, owner_peer()));
            let gate = state.with(|s| s.upgrade_gate().clone());
            let (send, frames) = tokio::sync::mpsc::unbounded_channel();
            let wire = Wire::default();
            let answered = |nonce| {
                let frames = wire.frames.borrow();
                frames
                    .iter()
                    .any(|frame| matches!(frame, FrameKind::Pong { nonce: n } if *n == nonce))
            };
            let token = tokio_util::sync::CancellationToken::new();
            tokio::task::spawn_local(handle_client(
                Feed::silent_on_close(frames),
                wire.clone(),
                state.clone(),
                client,
                token.clone(),
                token.clone(),
                None,
                TransportType::UnixSocket,
                false,
            ));
            let ask = |frame: &FrameKind| assert!(send.send(encode(frame)).is_ok());
            ask(&hello("typist"));
            ask(&FrameKind::Ping { nonce: 1 });
            settle().await;
            assert!(answered(1), "open before the upgrade");

            let closed = gate.close();
            assert!(closed.is_some());
            ask(&FrameKind::Ping { nonce: 2 });
            settle().await;
            assert!(!answered(2), "held");
            drop(closed);
            settle().await;
            assert!(answered(2), "and not lost");
            token.cancel();
        })
        .await;
    }
}
