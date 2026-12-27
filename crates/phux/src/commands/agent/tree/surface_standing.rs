//! `phux agent surface standing`: run the server's wanted mirrors
//! (`[[mirrors]]` and on-demand ones) as this process's children, each into
//! its `mirror-<target>` session's pane.
//!
//! A macOS server's children cannot hold Screen Recording access (TCC), so
//! there the server only keeps each session with a holding pane and Rune
//! runs this command; the mirrors it starts are Rune's descendants and the
//! grant prompts name Rune (`docs/resource-kinds.md#standing-mirrors`).
//! Every tick it reports this host's capture targets (`MIRROR_PROVIDE`)
//! and is answered with the mirrors to run. Once `phux update` replaces
//! its binary it stops its mirrors and exits; Rune starts the new binary,
//! whose mirrors re-adopt their surfaces.

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> Vec<(String, Vec<String>)> {
        let args = [
            "agent",
            "surface",
            "mirror",
            "--max-width",
            "800",
            "--",
            "display",
        ];
        vec![("mirror-display".to_owned(), args.map(str::to_owned).into())]
    }

    #[test]
    fn a_mirror_binds_to_its_session_and_exits_with_the_runner() {
        let reply = serde_json::json!({ "mirrors": [
            { "session": "mirror-display", "args": display()[0].1 },
            { "session": "bad" },
        ]});
        let mirrors = parse_mirrors(&reply);
        assert_eq!(mirrors, display());
        let args = argv(&mirrors[0].0, &mirrors[0].1, Path::new("/s"));
        let pid = std::process::id().to_string();
        assert_eq!(
            args,
            [
                "--socket",
                "/s",
                "agent",
                "surface",
                "mirror",
                "--pane",
                "mirror-display",
                "--parent-pid",
                &pid,
                "--max-width",
                "800",
                "--",
                "display"
            ]
        );
    }

    #[test]
    fn runs_wanted_mirrors_and_stops_removed_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("s");
        assert!(lock(&socket).is_some_and(|_held| lock(&socket).is_none()));
        let mut runs = BTreeMap::new();
        let exe = Path::new("/bin/sleep");
        let now = Instant::now();
        tick(exe, &socket, &display(), &mut runs, now);
        // `sleep` refuses these arguments and exits; it restarts after a
        // backoff, not at once.
        let pid =
            |runs: &BTreeMap<String, Run>| runs["mirror-display"].child.as_ref().map(Child::id);
        let first = pid(&runs).expect("started");
        let _ = runs
            .get_mut("mirror-display")
            .and_then(|r| r.child.as_mut())
            .map(Child::wait);
        tick(exe, &socket, &display(), &mut runs, now + TICK);
        assert_eq!(pid(&runs), Some(first), "backing off");
        tick(exe, &socket, &display(), &mut runs, now + TICK * 2);
        assert_ne!(pid(&runs), Some(first), "restarted");
        tick(exe, &socket, &[], &mut runs, now + TICK * 3);
        assert!(runs.is_empty());
    }

    async fn start_counting_server(
        socket: PathBuf,
    ) -> Result<
        (
            std::sync::Arc<std::sync::atomic::AtomicUsize>,
            tokio::sync::oneshot::Sender<()>,
            tokio::task::JoinHandle<Result<(), phux_server::ServerError>>,
        ),
        Box<dyn std::error::Error>,
    > {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let admissions = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&admissions);
        let policy = phux_server::policy::testing::FnPolicy::new(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(phux_server::policy::ConnectionGrant::owner())
        });
        let cfg = phux_server::ServerConfig {
            socket_path: socket,
            pre_seeded_session: None,
            seed_with_pty: false,
            seed_command: None,
            policy_engine: Some(Arc::new(policy)),
            ..phux_server::ServerConfig::with_default_socket()
        };
        let (ready, listening) = tokio::sync::oneshot::channel();
        let (shutdown, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = phux_server::ServerRuntime::new(cfg, Arc::new(phux_terminal::TerminalEngine))
            .on_listening(move |_| {
                let _ = ready.send(());
            });
        let task = tokio::task::spawn_local(server.run_async(async {
            let _ = stopped.await;
        }));
        tokio::time::timeout(Duration::from_secs(15), listening).await??;
        Ok((admissions, shutdown, task))
    }

    #[tokio::test]
    async fn idle_provider_keeps_one_connection_and_reconnects_after_restart()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::Ordering;

        const TARGETS: &str = r#"[{"target":"display","kind":"display","label":"fake"}]"#;

        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("phux.sock");
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (admissions1, shutdown1, server1) =
                    start_counting_server(socket.clone()).await?;
                let mut provider = Provider::new(socket.clone());

                for _ in 0..3 {
                    let mirrors = provider.provide(TARGETS).await?;
                    assert!(mirrors.is_empty());
                }
                assert_eq!(
                    admissions1.load(Ordering::SeqCst),
                    1,
                    "idle ticks must reuse one connection"
                );

                // A server-level error leaves the wire synchronized, so the
                // provider keeps the same connection.
                assert!(provider.provide("not-an-array").await.is_err());
                assert!(provider.provide(TARGETS).await?.is_empty());
                assert_eq!(admissions1.load(Ordering::SeqCst), 1);

                // Stop the first server: the provider reports the outage and
                // drops its stale connection.
                let _ = shutdown1.send(());
                server1.await??;
                assert!(provider.provide(TARGETS).await.is_err());

                // Once a new server listens on the same socket, the provider
                // opens one connection and keeps it across ticks.
                let (admissions2, shutdown2, server2) =
                    start_counting_server(socket.clone()).await?;
                for _ in 0..2 {
                    assert!(provider.provide(TARGETS).await?.is_empty());
                }
                assert_eq!(admissions2.load(Ordering::SeqCst), 1);

                // An in-place restart between ticks recovers in the same tick
                // without returning an error or opening extra connections.
                let _ = shutdown2.send(());
                server2.await??;
                let (admissions3, shutdown3, server3) =
                    start_counting_server(socket.clone()).await?;
                assert!(provider.provide(TARGETS).await?.is_empty());
                assert!(provider.provide(TARGETS).await?.is_empty());
                assert_eq!(admissions3.load(Ordering::SeqCst), 1);

                provider.shutdown().await;
                let _ = shutdown3.send(());
                server3.await??;
                Ok(())
            })
            .await
    }
}
