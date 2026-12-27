use super::{TerminalActor, debug};

impl TerminalActor {
    /// React to PTY EOF: stop reading, reap the child, record the exit
    /// facet. The actor stays alive for late `SnapshotRequest`s and orderly
    /// shutdown; the run loop fires `exit_notify`.
    pub(in crate::actor) async fn handle_pty_eof(&mut self) {
        debug!("PTY EOF; recording exit and keeping actor alive");
        let exit = self.process.observe_eof().await;
        // The program quit on its own. A signal may be the server or the
        // host going down, which is what the token is kept for.
        if exit.status.is_some() {
            self.resume.forget();
        }
        if self.program_status.expire_active() {
            self.publish_program_status();
        }
    }
}
