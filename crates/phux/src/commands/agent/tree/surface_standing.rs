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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;
use phux_client::org::OrgError;
use phux_config::socket::default_socket_path;
use phux_server::runtime::MirrorSlot;

/// How often the config is re-read and exited mirrors restarted.
const TICK: Duration = Duration::from_secs(2);

/// One mirror this process runs.
#[derive(Default)]
struct Run {
    child: Option<Child>,
    slot: MirrorSlot,
}

impl Run {
    fn alive(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) fn run_standing(socket: Option<PathBuf>) -> ExitCode {
    let socket = socket.unwrap_or_else(default_socket_path);
    let Some(_lock) = lock(&socket) else {
        eprintln!("another `phux agent surface standing` runs this server's mirrors");
        return ExitCode::SUCCESS;
    };
    let exe = match phux_config::instance::running_executable() {
        Ok(exe) => exe,
        Err(err) => {
            eprintln!("phux agent surface standing: {err}");
            return ExitCode::FAILURE;
        }
    };
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let mut wanted = Vec::new();
    let mut runs: BTreeMap<String, Run> = BTreeMap::new();
    let mut provider = Provider::new(socket.clone());
    loop {
        if replaced(&exe) {
            eprintln!("phux was updated; restarting the mirrors on the new binary");
            rt.block_on(provider.shutdown());
            runs.values_mut().for_each(Run::stop);
            return ExitCode::SUCCESS;
        }
        match rt.block_on(provider.provide_targets()) {
            Ok(mirrors) => wanted = mirrors,
            Err(err) => {
                eprintln!("the server's mirrors are unknown, keeping the running ones: {err}");
            }
        }
        tick(&exe, &socket, &wanted, &mut runs, Instant::now());
        std::thread::sleep(TICK);
    }
}

/// Whether `exe` (this process's own binary) was replaced since it started.
fn replaced(exe: &Path) -> bool {
    let pid = i32::try_from(std::process::id()).unwrap_or(0);
    phux_resource::proc_query::runs_replaced_executable(pid, exe) == Some(true)
}

/// Persistent owner-socket connection for `MIRROR_PROVIDE` ticks.
///
/// An idle provider keeps one connection while the server stays up, and
/// reconnects once on a dropped socket (such as a server restart) before
/// failing a tick.
struct Provider {
    socket: PathBuf,
    conn: Option<Connection>,
}

impl Provider {
    const fn new(socket: PathBuf) -> Self {
        Self { socket, conn: None }
    }

    /// Report this host's targets; the server answers with `(session, mirror
    /// arguments)` for every mirror to run.
    async fn provide_targets(&mut self) -> Result<Vec<(String, Vec<String>)>, String> {
        let targets = phux_producer::surface::targets().unwrap_or_default();
        let targets = serde_json::to_string(&targets).map_err(|err| err.to_string())?;
        self.provide(&targets).await
    }

    async fn provide(&mut self, targets: &str) -> Result<Vec<(String, Vec<String>)>, String> {
        if let Some(conn) = self.conn.as_mut() {
            match phux_client::mirror::provide_on(conn, targets.to_owned()).await {
                Ok(reply) => return Ok(parse_mirrors(&reply)),
                Err(err @ OrgError::Server { .. }) => return Err(err.to_string()),
                Err(OrgError::Attach(err)) if !err.is_timeout() => self.conn = None,
                Err(err) => {
                    self.conn = None;
                    return Err(err.to_string());
                }
            }
        }
        self.connect_and_provide(targets).await
    }

    async fn connect_and_provide(
        &mut self,
        targets: &str,
    ) -> Result<Vec<(String, Vec<String>)>, String> {
        let mut conn = Connection::connect(&self.socket)
            .await
            .map_err(|err| err.to_string())?;
        match phux_client::mirror::provide_on(&mut conn, targets.to_owned()).await {
            Ok(reply) => {
                self.conn = Some(conn);
                Ok(parse_mirrors(&reply))
            }
            Err(err @ OrgError::Server { .. }) => {
                self.conn = Some(conn);
                Err(err.to_string())
            }
            Err(err) => Err(err.to_string()),
        }
    }

    async fn shutdown(&mut self) {
        if let Some(conn) = self.conn.take() {
            conn.shutdown().await;
        }
    }
}

fn parse_mirrors(reply: &serde_json::Value) -> Vec<(String, Vec<String>)> {
    let strings = |v: &serde_json::Value| -> Option<Vec<String>> {
        v.as_array()?
            .iter()
            .map(|a| a.as_str().map(str::to_owned))
            .collect()
    };
    reply["mirrors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| Some((m["session"].as_str()?.to_owned(), strings(&m["args"])?)))
        .collect()
}

fn tick(
    exe: &Path,
    socket: &Path,
    mirrors: &[(String, Vec<String>)],
    runs: &mut BTreeMap<String, Run>,
    now: Instant,
) {
    let wanted: BTreeMap<String, Vec<String>> = mirrors
        .iter()
        .map(|(name, args)| (name.clone(), argv(name, args, socket)))
        .collect();
    runs.retain(|name, run| {
        let keep = wanted.contains_key(name);
        if !keep {
            run.stop();
        }
        keep
    });
    for (name, args) in wanted {
        let run = runs.entry(name.clone()).or_default();
        let mut alive = run.alive();
        if alive && run.slot.changed(&args) {
            run.stop();
            run.slot = MirrorSlot::default();
            alive = false;
        }
        if !run.slot.due(alive, now) {
            continue;
        }
        run.slot.started(now, args.clone());
        match Command::new(exe)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
        {
            Ok(child) => run.child = Some(child),
            Err(err) => eprintln!("standing mirror {name} failed to start: {err}"),
        }
    }
}

/// A mirror's arguments (`agent surface mirror ... -- TARGET`) bound to
/// its session's pane, exiting with this process.
fn argv(session: &str, mirror: &[String], socket: &Path) -> Vec<String> {
    let mut args = vec!["--socket".to_owned(), socket.to_string_lossy().into_owned()];
    let (verb, flags) = mirror.split_at(mirror.len().min(3));
    args.extend(verb.iter().cloned());
    args.extend([
        "--pane".to_owned(),
        session.to_owned(),
        "--parent-pid".to_owned(),
        std::process::id().to_string(),
    ]);
    args.extend(flags.iter().cloned());
    args
}

/// One runner per server: a second Rune leaves the mirrors to the first.
fn lock(socket: &Path) -> Option<std::fs::File> {
    let mut path = socket.as_os_str().to_owned();
    path.push(".mirrors.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(path))
        .ok()?;
    rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).ok()?;
    Some(file)
}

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
