//! The sign-in ahead of a dial's deadline, against a fake ssh.

use std::ffi::OsString;

thread_local! {
    /// The ssh [`program`](super::program) runs on this thread instead, without
    /// touching the process's `PHUX_SSH`.
    pub(super) static FAKE_SSH: std::cell::RefCell<Option<OsString>> =
        const { std::cell::RefCell::new(None) };
}

/// A one-shot dial signs in before its deadline: a sign-in that outlasts
/// it still connects, rather than finding "no answer".
#[cfg(unix)]
#[tokio::test]
async fn a_one_shot_dial_signs_in_before_its_deadline() {
    // The lane is up until its stdin closes.
    let (_dir, asked) = fake_ssh("exec cat");
    let dial = crate::session::Dial::Ssh {
        destination: format!("me@slow-touch-once-{}", std::process::id()),
        remote_phux: "phux".to_owned(),
        no_server: crate::session::NoServer::Start,
        askpass: None,
    };
    let bound = std::time::Duration::from_millis(300);
    let session = crate::session::Session::dial_within(&dial, bound).await;
    assert!(session.is_ok(), "{session:?}");
    let asked = std::fs::read_to_string(&asked).unwrap_or_default();
    assert_eq!(asked.lines().count(), 1, "signed in");
}

/// Run a fake ssh on this thread: `-O check` finds the master once a login
/// made it, the login takes a second and appends to the returned file, and
/// the lane runs `lane`.
#[cfg(unix)]
fn fake_ssh(lane: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let (asked, up) = (dir.path().join("asked"), dir.path().join("up"));
    let ssh = dir.path().join("ssh");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n\
         *' -O check '*) test -e '{up}' ;;\n\
         *' -N '*) echo >> '{asked}'; sleep 1; touch '{up}' ;;\n\
         *) {lane} ;;\nesac\n",
        up = up.display(),
        asked = asked.display(),
    );
    std::fs::write(&ssh, script).expect("write");
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    FAKE_SSH.with_borrow_mut(|fake| *fake = Some(ssh.into()));
    (dir, asked)
}
