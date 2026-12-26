//! A host that is there and never answers.

use tokio::task::JoinHandle;

/// A loopback port held for the test's lifetime by a listener that accepts
/// and immediately drops every connection. Unlike a reserved-then-released
/// number, no neighbour (or a later satellite) can bind it and answer as the
/// "dead" host.
pub(super) struct DeadEndpoint {
    port: u16,
    accept: JoinHandle<()>,
}

impl DeadEndpoint {
    pub(super) async fn reserve() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept = tokio::task::spawn_local(async move {
            while let Ok((conn, _)) = listener.accept().await {
                drop(conn);
            }
        });
        Self { port, accept }
    }

    pub(super) const fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for DeadEndpoint {
    fn drop(&mut self) {
        self.accept.abort();
    }
}
