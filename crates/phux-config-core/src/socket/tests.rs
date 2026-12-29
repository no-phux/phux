use super::*;
use std::os::unix::net::UnixListener;

#[test]
fn production_socket_is_refused_through_a_symlinked_directory() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let production = real.join("phux.sock");

    let refusal = refuse_if_same_socket(&link.join("phux.sock"), &production)
        .expect_err("the same socket through a symlink is still production");
    assert!(refusal.contains("development build"), "{refusal}");
    assert!(refuse_if_same_socket(&real.join("other.sock"), &production).is_ok());
    assert!(refuse_if_same_socket(&dir.path().join("phux.sock"), &production).is_ok());
}

#[test]
fn test_binaries_may_not_use_the_production_socket() {
    // Tests are dev builds, so the live guard applies to them too.
    for production in production_socket_candidates() {
        assert!(refuse_dev_on_production(&production).is_err());
    }
    for name in BOTH {
        let socket = Path::new("/run/user/1000/phux").join(name);
        assert!(refuse_dev_on_production(&socket).is_err(), "{name}");
        let known = production_socket_candidates();
        assert!(known.iter().any(|path| path.ends_with(name)), "{name}");
    }
    // A sandbox that pins the released layout under a temp runtime dir
    // is not production.
    let dir = tempfile::tempdir().unwrap();
    assert!(refuse_dev_on_production(&dir.path().join("run/phux/phux.sock")).is_ok());
}

#[test]
fn dev_builds_skip_an_inherited_production_socket() {
    let production = production_socket_candidates().remove(0);
    let env = || Some(production.clone().into_os_string());
    assert_eq!(inherited_socket(env(), true), None);
    assert_eq!(inherited_socket(env(), false), Some(production.clone()));
    let custom = PathBuf::from("/tmp/custom/phux.sock");
    assert_eq!(
        inherited_socket(Some(custom.clone().into_os_string()), true),
        Some(custom)
    );
    assert_eq!(inherited_socket(None, true), None);
    assert_eq!(inherited_socket(Some(OsString::new()), false), None);
}

#[test]
fn only_the_login_runtime_layout_matches() {
    for (path, login) in [
        ("/run/user/501/phux/phux.sock", true),
        ("/run/user/501/phux/phux2.sock", true),
        ("/run/user/501/phux/other.sock", false),
        ("/run/user/501/phux-dev/phux.sock", false),
        ("/run/user/x/phux/phux.sock", false),
        ("/tmp/run/user/501/phux/phux.sock", false),
    ] {
        assert_eq!(is_login_runtime_socket(Path::new(path)), login, "{path}");
    }
}

#[test]
fn a_bound_socket_probes_live() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("phux.sock");
    let _listener = UnixListener::bind(&path).expect("bind");
    assert_eq!(probe(&path), SocketState::Live);
    assert!(!probe(&path).needs_server());
}

#[test]
fn a_socket_whose_server_died_probes_stale() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("phux.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    // Closing the listener without unlinking is exactly what a SIGKILLed
    // server leaves behind — the file remains, nothing accepts.
    drop(listener);
    assert!(path.exists(), "the socket file must outlive the listener");
    assert_eq!(probe(&path), SocketState::Stale);
    assert!(
        probe(&path).needs_server(),
        "a stale socket must not block auto-spawn — this is phux-zomb.1"
    );
}

/// A refusing socket whose server still holds the lock is a busy live
/// server (macOS refuses a full backlog like a dead socket): it probes
/// live and is never reaped. Released, the same entry is stale.
#[test]
fn a_held_server_lock_keeps_a_refusing_socket_live() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("phux.sock");
    drop(UnixListener::bind(&path).expect("bind"));
    let lock = std::fs::File::create(server_lock_path(&path)).expect("lock file");
    lock.lock().expect("hold the server lock");

    assert_eq!(probe(&path), SocketState::Live);
    assert!(
        !reap_stale(&path).expect("reap"),
        "a held lock is not reaped"
    );
    assert!(path.exists());

    lock.unlock().expect("release");
    assert_eq!(probe(&path), SocketState::Stale);
}

#[test]
fn reaping_removes_a_stale_entry_and_unblocks_bind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("phux.sock");
    drop(UnixListener::bind(&path).expect("bind"));
    assert!(reap_stale(&path).expect("reap"), "stale entry is removed");
    assert_eq!(probe(&path), SocketState::Absent);
    // The whole point: a fresh server can now bind.
    UnixListener::bind(&path).expect("rebind after reap");
}

#[test]
fn reaping_refuses_to_unlink_a_live_socket() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("phux.sock");
    let _listener = UnixListener::bind(&path).expect("bind");
    assert!(
        !reap_stale(&path).expect("reap"),
        "live socket is untouched"
    );
    assert!(path.exists(), "a live server keeps its socket");
}

#[test]
fn reaping_leaves_an_ordinary_file_alone() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes");
    std::fs::write(&path, "mine")?;
    assert!(!reap_stale(&path)?);
    assert_eq!(std::fs::read_to_string(&path)?, "mine");
    Ok(())
}

#[test]
fn reaping_a_missing_path_is_not_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!reap_stale(&dir.path().join("nope.sock")).expect("reap"));
}

#[test]
fn the_spawn_lock_is_a_sibling_of_the_socket() {
    let socket = default_socket_path();
    let lock = spawn_lock_path(&socket);
    assert_eq!(lock.parent(), socket.parent());
    assert_ne!(lock, socket, "the lock must not be the socket itself");
    let of_one = spawn_lock_path(&socket.with_file_name(LINE_ONE_SOCKET));
    assert_eq!(of_one.file_name().unwrap(), "spawn.lock");
    assert_ne!(lock, of_one, "both servers may start at once");
}

#[test]
fn custom_sockets_have_distinct_spawn_locks() {
    let first = Path::new("/tmp/phux/first.sock");
    let second = Path::new("/tmp/phux/second.sock");

    assert_ne!(spawn_lock_path(first), spawn_lock_path(second));
    assert_eq!(
        spawn_lock_path(first),
        Path::new("/tmp/phux/first.sock.spawn.lock")
    );
}
