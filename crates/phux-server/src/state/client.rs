/// Server-assigned client id, monotonic from 1, used only for routing
/// inside [`super::ServerState`] (not the wire `ClientId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u64);

#[cfg(test)]
mod connection_cancellation_tests {
    use super::*;

    #[test]
    fn connection_cancellation_survives_detach_and_is_removed_on_forget() {
        let mut state = ServerState::new();
        let client = state.clients_mut().new_client_id();
        let token = CancellationToken::new();
        state.set_client_connection_cancellation(client, token.clone());

        state.detach(client);
        let registered = state
            .client_connection_cancellation(client)
            .expect("detach preserves connection-scoped cancellation");
        registered.cancel();
        assert!(token.is_cancelled());

        state.forget_connection(client);
        assert!(state.client_connection_cancellation(client).is_none());
    }
}
