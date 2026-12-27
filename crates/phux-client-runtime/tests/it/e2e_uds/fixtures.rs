//! Shared real-server fixtures for the Unix-socket end-to-end tests.

use super::*;

/// A client that attaches to `main` at 40x8 and redials on the agent ladder.
pub(super) fn options() -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: "phux-client-runtime-e2e".to_owned(),
            attach: Some(AttachTarget::ByName("main".to_owned())),
            viewport: (40, 8),
            ..ControlOptions::default()
        },
        connect: ConnectOptions {
            // A local socket comes back in well under a second.
            ladder: Ladder::LOCAL_UPGRADE,
            ..ConnectOptions::default()
        },
    }
}

pub(super) fn send_text(client: &Client, terminal: &ResourceId, text: &str) -> bool {
    client.with_control(|control| control.send_text(terminal, text))
}

/// Spawn `/bin/cat` through `client` and wait until it takes input.
pub(super) async fn spawn_cat(client: &Client) -> ResourceId {
    let cat = SpawnRequest {
        command: Some(vec!["/bin/cat".to_owned()]),
        ..SpawnRequest::default()
    };
    let request_id = client.with_control(|c| c.spawn_terminal(cat));
    let terminal = wait_for_event(client, "RESOURCE_SPAWNED", |event| match event {
        Event::TerminalSpawned {
            request_id: id,
            terminal_id: Some(terminal_id),
            ..
        } if *id == request_id => Some(terminal_id.clone()),
        Event::TerminalSpawned {
            request_id: id,
            error: Some(error),
            ..
        } if *id == request_id => panic!("spawn failed: {error}"),
        _ => None,
    })
    .await;
    // `input_ready` round-trips to the engine owner. On this task that blocks
    // the server sharing `run_local`, so poll it on the blocking pool.
    let start = Instant::now();
    loop {
        let client = client.clone();
        let terminal_id = terminal.clone();
        let ready = tokio::task::spawn_blocking(move || client.input_ready(&terminal_id))
            .await
            .expect("sample input readiness");
        if ready {
            break;
        }
        assert!(
            start.elapsed() < DEADLINE,
            "timed out waiting for the spawned terminal to accept input"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    terminal
}

/// Spawn `/bin/cat` in group 1 from a raw `controller` connection, as
/// `request_id`; returns the new pane.
pub(super) async fn controller_spawn_cat(
    controller: &mut UnixStream,
    request_id: u32,
) -> ResourceId {
    let spawn = spawn(request_id, &["/bin/cat"], Some((40, 8)));
    send_frame(controller, &spawn).await.unwrap();
    recv_until(controller, |frame| spawned(frame, request_id))
        .await
        .unwrap()
        .unwrap()
}

/// A runtime client on this server with `options`, once it attached.
pub(super) async fn attached(server: &OldServer, options: ClientOptions) -> Client {
    let client = Runtime::connect(Target::uds(&server.socket), options).expect("connect");
    wait_for_status(&client, Status::Attached).await;
    client
}

/// A Unix-socket relay to `server` that can turn every connection it has
/// already accepted into a black hole: still open, never answering, the
/// half-open link a dead NAT mapping or a stale USB forward leaves behind.
/// Connections accepted after the freeze relay normally.
pub(super) fn freezable_relay(
    server: std::path::PathBuf,
    listen: &std::path::Path,
) -> Arc<AtomicUsize> {
    // Connections with an index below this value are black-holed.
    let frozen_below = Arc::new(AtomicUsize::new(0));
    let listener = UnixListener::bind(listen).unwrap();
    let freeze = Arc::clone(&frozen_below);
    tokio::task::spawn_local(async move {
        let mut index = 0usize;
        while let Ok((client, _)) = listener.accept().await {
            let Ok(upstream) = UnixStream::connect(&server).await else {
                continue;
            };
            let this = index;
            index += 1;
            let (client_read, client_write) = client.into_split();
            let (upstream_read, upstream_write) = upstream.into_split();
            for (mut from, mut to) in [
                (
                    Box::new(client_read) as Box<dyn tokio::io::AsyncRead + Unpin>,
                    Box::new(upstream_write) as Box<dyn tokio::io::AsyncWrite + Unpin>,
                ),
                (Box::new(upstream_read) as _, Box::new(client_write) as _),
            ] {
                let freeze = Arc::clone(&freeze);
                tokio::task::spawn_local(async move {
                    let mut buf = vec![0u8; 16 * 1024];
                    loop {
                        let Ok(n) = from.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        // Frozen: swallow the bytes and keep the socket open.
                        if this < freeze.load(Ordering::SeqCst) {
                            continue;
                        }
                        if to.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                });
            }
        }
    });
    frozen_below
}

/// A listener that answers every WebSocket upgrade with 401: the pairing
/// gate refusing a token, which no retry can change. Returns the port and
/// the count of connections it accepted.
pub(super) async fn refuse_with_401() -> (u16, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&accepted);
    tokio::task::spawn_local(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            counter.fetch_add(1, Ordering::SeqCst);
            // Read the whole upgrade request before answering, so the
            // client never sees a reset instead of the status line.
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buf[..read]),
                }
            }
            let _ = stream
                .write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            drop(stream);
        }
    });
    (port, accepted)
}
