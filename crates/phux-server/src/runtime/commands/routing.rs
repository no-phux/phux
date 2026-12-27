//! Command context, entry point, and routing ahead of local dispatch.

#[cfg(test)]
impl CommandContext {
    /// `client_id`'s context on a fresh Unix-socket connection.
    pub(in crate::runtime) fn for_test(
        state: &SharedState,
        client_id: ClientId,
        out_tx: &tokio::sync::mpsc::Sender<Outbound>,
    ) -> Self {
        Self {
            state: state.clone(),
            client_id,
            out_tx: out_tx.clone(),
            client_caps: ClientCapabilities::default(),
            profile: Some(BootstrapProfile::SynthesizedVtRaw),
            limits: BootstrapLimits::default(),
            input_lane: None,
            token: CancellationToken::new(),
            root_token: CancellationToken::new(),
            defer_subscription: false,
        }
    }
}
