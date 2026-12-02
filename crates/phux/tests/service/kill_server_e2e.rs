//! `phux kill --server`. The stop is the `SHUTDOWN` wire command, not a
//! signal: a signal-killed server would be restarted by launchd's
//! `KeepAlive{SuccessfulExit: false}`, and a deliberate stop must stick.

use crate::support::{LiveServer, phux_on};

#[test]
fn kill_server_stops_the_server_and_frees_the_socket() {
    let server = LiveServer::start("doomed");
    let socket = &server.socket;

    let killed = phux_on(socket, &["kill", "--server"]);

    assert!(
        killed.status.success(),
        "kill --server must succeed.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&killed.stdout),
        String::from_utf8_lossy(&killed.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&killed.stderr),
        "phux: ok: server stopped\n"
    );
    assert!(std::os::unix::net::UnixStream::connect(socket).is_err());
    assert!(!socket.exists());
}

#[test]
fn kill_server_reaps_a_stale_socket() {
    let (_dir, ref socket) = LiveServer::cold();

    // Exactly what a SIGKILLed server leaves behind.
    let listener = std::os::unix::net::UnixListener::bind(socket).expect("bind");
    drop(listener);
    assert!(socket.exists());

    let killed = phux_on(socket, &["kill", "--server"]);

    assert!(killed.status.success());
    assert!(!socket.exists());
}
