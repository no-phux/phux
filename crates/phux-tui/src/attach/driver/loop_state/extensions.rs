//! Explicit portable invocation retirement before the attach loop can return
//! (or a signal can exit the process). Drop remains only a cancellation fallback.
impl super::SessionLoop {
    pub(super) fn recover_retired_couriers(&self, conn: &super::Connection) {
        if let (Some(crate::attach::Dial::Uds(socket)), Some(server)) =
            (self.control_dial.as_deref(), conn.server_id())
        {
            tokio::spawn(crate::attach::plugin_session::courier::recovery::run(
                socket.clone(),
                server.to_vec(),
            ));
        }
    }

    pub(super) async fn shutdown_on_signal(&mut self, code: i32) -> ! {
        self.retire_extensions().await;
        super::step::exit_on_signal(code)
    }

    pub(super) fn plugin_deadline(&mut self) -> Option<tokio::time::Instant> {
        if !self.plugin_sessions.busy() {
            self.plugin_sessions.poll_at = None;
            return None;
        }
        Some(*self.plugin_sessions.poll_at.get_or_insert_with(|| {
            tokio::time::Instant::now() + std::time::Duration::from_millis(20)
        }))
    }

    pub(in crate::attach::driver) async fn retire_extensions(&mut self) {
        self.retire_lua();
        self.plugin_sessions.queued = None;
        self.plugin_sessions.profiles.clear();
        for invocation in &mut self.plugin_sessions.legacy {
            invocation.cancel();
        }
        for mut invocation in std::mem::take(&mut self.plugin_sessions.legacy) {
            invocation.shutdown().await;
        }
        if let Some(mut invocation) = self.plugin_sessions.active.take() {
            invocation.retire_dialog();
            self.overlays.dismiss_expired();
            invocation.shutdown().await;
        }
    }
}
