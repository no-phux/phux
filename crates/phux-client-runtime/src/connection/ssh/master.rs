//! The login that becomes phux's ssh master, one at a time per destination
//! on this machine, retried when sshd drops it before it starts.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt as _;

use super::{HOST_KEY_REFUSED, host_key_remedy, master_options, program};

/// Whether ssh's stderr says sshd closed the connection before the login
/// began: what sshd's `MaxStartups` does to connections over its limit,
/// so trying again shortly can work and nothing ran on the host.
///
/// A refused password or key, or a refused host key, is never one: asking
/// again would bring a dialog straight back, or wear down a host-key check.
#[must_use]
pub fn pre_auth_drop(stderr: &str) -> bool {
    let refused = sign_in_refused(stderr)
        || [HOST_KEY_REFUSED, "IDENTIFICATION HAS CHANGED"]
            .iter()
            .any(|marker| stderr.contains(marker));
    !refused
        && stderr.lines().map(str::trim).any(|line| {
            line.contains("kex_exchange_identification")
                || line.contains("ssh_exchange_identification")
                || ((line.starts_with("Connection closed by ")
                    || line.starts_with("Connection reset by "))
                    && line.contains(" port "))
        })
}

/// What ssh prints when the agent declines to sign: a key that needs a
/// touch or an approval nobody gave.
pub const AGENT_REFUSED: &str = "agent refused operation";

/// Whether ssh's words say the sign-in itself was refused.
///
/// No key or password was accepted, the agent declined to sign, or the host
/// gave up on the keys offered. Trying again without a person would bring
/// the prompt straight back, or count against the host's limit on failed
/// logins. An OS error that reads "Permission denied" is not one.
#[must_use]
pub fn sign_in_refused(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        (line.contains("Permission denied") && !line.contains("os error"))
            || line.contains("Too many authentication failures")
            || line.contains(AGENT_REFUSED)
    })
}

/// Whether a failure's words say only a person can make the next ssh
/// attempt different: [`sign_in_refused`], or ssh refusing the host key.
#[must_use]
pub fn needs_person(detail: &str) -> bool {
    sign_in_refused(detail) || detail.contains(HOST_KEY_REFUSED)
}

/// Whether a failed ssh login is worth trying again.
///
/// That is [`pre_auth_drop`], or ssh saying nothing at all, which is how that drop looks under the
/// `LogLevel ERROR` generated configs often set. Only for runs whose remote
/// command never exits 255 itself, as phux's never do.
#[must_use]
pub fn retry_login(stderr: &str) -> bool {
    pre_auth_drop(stderr) || stderr.trim().is_empty()
}

/// How long to wait before retry number `retry` (from 0) of a login that
/// [`pre_auth_drop`] says never started, or `None` once out of retries.
/// The jitter spreads out many dials that were dropped together.
#[must_use]
pub fn pre_auth_retry_delay(retry: u32) -> Option<Duration> {
    use std::hash::BuildHasher as _;
    const RETRIES: u32 = 3;
    (retry < RETRIES).then(|| {
        let base = 250_u64 << retry;
        let jitter = std::collections::hash_map::RandomState::new().hash_one(retry) % base;
        Duration::from_millis(base + jitter)
    })
}

/// Take the lock dials to `destination` from every phux process on this
/// machine share, so the first logs in and the rest ride its master instead
/// of each asking for a password or a touch. A `flock`, held until the
/// returned lock drops; `None` when it cannot be taken, and the login goes
/// ahead unlocked. Polled rather than blocked on, so a dial cancelled
/// behind someone else's prompt leaves no thread waiting.
#[cfg(unix)]
async fn login_lock(dir: &Path, destination: &str) -> Option<LoginLock> {
    use std::os::unix::fs::MetadataExt as _;
    // ponytail: other characters fold to `_`, so two destinations may share
    // a lock and take turns needlessly; harmless.
    let name: String = destination
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(format!("{name}.login"));
    loop {
        let file = std::fs::File::create(&path).ok()?;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(std::fs::TryLockError::Error(_)) => return None,
            }
        }
        // The holder before us removes the file as it lets go: a lock on
        // that file guards nothing, so take the one at the path now.
        let held = file.metadata().ok()?;
        if std::fs::metadata(&path)
            .is_ok_and(|now| (now.dev(), now.ino()) == (held.dev(), held.ino()))
        {
            return Some(LoginLock { path, _file: file });
        }
    }
}

/// A held [`login_lock`]. Dropping it removes the file before letting go,
/// so no lock file outlives the login it guarded.
#[cfg(unix)]
struct LoginLock {
    path: std::path::PathBuf,
    _file: std::fs::File,
}

#[cfg(unix)]
impl Drop for LoginLock {
    fn drop(&mut self) {
        // Still locked here: the file closes, and unlocks, after this.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Log in to `destination` and keep the login as phux's ssh master, unless
/// one is up or phux has no control directory. With `askpass`, ssh asks
/// through it, as the CLI does from a terminal; without, the login never
/// prompts (`BatchMode`), so it works for a key that needs no one.
///
/// `Err` is final and worded for the person: the sign-in was cancelled or
/// refused ([`sign_in_refused`]), or ssh refused the host key. Asking again
/// would bring the prompt or the touch straight back, so only a person's
/// Retry should. Any other failure, such as not reaching the host, is left
/// to the dial, so a network that is down is waited out without a prompt.
pub(in super::super) async fn ensure(
    destination: &str,
    askpass: Option<&Path>,
) -> Result<(), String> {
    phux_dial::network::ssh().map_err(|err| err.to_string())?;
    let Some(dir) = phux_config_core::instance::ssh_control_dir(true) else {
        return Ok(());
    };
    #[cfg(unix)]
    let _one_at_a_time = login_lock(&dir, destination).await;
    if alive(&dir, destination).await {
        return Ok(());
    }
    let mut retry = 0;
    loop {
        let Some(said) = login(&dir, destination, askpass).await else {
            return Ok(());
        };
        match pre_auth_retry_delay(retry).filter(|_| retry_login(&said)) {
            Some(delay) => tokio::time::sleep(delay).await,
            None => return login_refusal(&said, destination).map_or(Ok(()), Err),
        }
        retry += 1;
    }
}

/// [`ensure`] for a dial, not a driver; a refusal is `PermissionDenied`.
pub(in super::super) async fn sign_in_once(
    destination: &str,
    askpass: Option<&Path>,
) -> std::io::Result<()> {
    ensure(destination, askpass)
        .await
        .map_err(|refused| std::io::Error::new(std::io::ErrorKind::PermissionDenied, refused))
}

async fn alive(dir: &Path, destination: &str) -> bool {
    tokio::process::Command::new(program())
        .args(["-o", &format!("ControlPath={}/%C", dir.display())])
        .args(["-O", "check", "--", destination])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// One master login. `None` when it succeeded or ssh could not run (the
/// dial reports that); otherwise what ssh said.
async fn login(dir: &Path, destination: &str, askpass: Option<&Path>) -> Option<String> {
    let mut command = tokio::process::Command::new(program());
    super::agent::use_agent(&mut command);
    command.args(master_options(dir));
    match askpass {
        Some(askpass) => super::askpass_env(&mut command, askpass),
        None => {
            command.args(["-o", "BatchMode=yes"]);
        }
    }
    let mut child = command
        // `-f` backgrounds once authenticated; `-N` runs nothing remotely.
        .args(["-f", "-N", "--", destination])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let stderr = child.stderr.take();
    if child.wait().await.is_ok_and(|status| status.success()) {
        // The master forked off holding stderr; nothing to read.
        return None;
    }
    let mut said = String::new();
    if let Some(mut stderr) = stderr {
        let _ = stderr.read_to_string(&mut said).await;
    }
    Some(said)
}

/// The final reason in a failed login's stderr, if it has one, followed
/// by ssh's own words, which name the key or agent that refused.
fn login_refusal(stderr: &str, destination: &str) -> Option<String> {
    let why = if let Some(remedy) = host_key_remedy(stderr, destination) {
        format!("ssh refused {destination}'s host key: {remedy}")
    } else if sign_in_refused(stderr) {
        super::failure_hint(stderr, destination).unwrap_or_else(|| {
            format!(
                "the ssh sign-in to {destination} was cancelled or refused; connect again to retry"
            )
        })
    } else {
        return None;
    };
    Some(format!("{why}\n{}", stderr.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_cancelled_or_refused_sign_in_ends_the_session() {
        let denied = "me@box: Permission denied (publickey,keyboard-interactive).";
        let why = login_refusal(denied, "box").expect("final");
        assert!(why.contains("cancelled") && why.ends_with(denied), "{why}");
        // ssh's words stay in, so a consumer still reads the refusal back.
        assert!(needs_person(&why), "{why}");
        let host_key = "Host key verification failed.";
        let why = login_refusal(host_key, "box").expect("final");
        assert!(why.contains("host key") && needs_person(&why), "{why}");
        let declined = "sign_and_send_pubkey: signing failed for ED25519-SK \"me@mac\" from \
                        agent: agent refused operation";
        let why = login_refusal(declined, "box").expect("a declined touch is final");
        assert!(
            why.contains(r#"ED25519-SK "me@mac""#),
            "names the key: {why}"
        );
        // An unreachable host walks the ladder, so a down network heals.
        let unreachable = "ssh: connect to host box port 22: No route to host";
        assert_eq!(login_refusal(unreachable, "box"), None);
        let dropped = "kex_exchange_identification: read: Connection reset by peer";
        assert_eq!(login_refusal(dropped, "box"), None);
    }

    /// A refused key or password, an agent that declined to sign, and a host
    /// that gave up on the keys offered all need a person; a network that is
    /// down, sshd dropping the login, and an OS error do not.
    #[test]
    fn a_sign_in_needs_a_person_only_when_ssh_says_it_was_refused() {
        for refused in [
            "me@box: Permission denied (publickey).",
            "Permission denied, please try again.\nme@box: Permission denied (password).",
            "sign_and_send_pubkey: signing failed for ECDSA-SK \"k\" from agent: agent refused operation",
            "Received disconnect from 10.0.0.5 port 22:2: Too many authentication failures",
        ] {
            assert!(sign_in_refused(refused), "{refused}");
            assert!(needs_person(refused), "{refused}");
        }
        for other in [
            "ssh: connect to host box port 22: No route to host",
            "kex_exchange_identification: read: Connection reset by peer",
            "box: could not connect to /tmp/s.sock: Permission denied (os error 13)",
            "",
        ] {
            assert!(!sign_in_refused(other), "{other}");
            assert!(!needs_person(other), "{other}");
        }
        assert!(needs_person("Host key verification failed."));
    }

    /// What sshd prints when `MaxStartups` drops a connection is retried;
    /// a refused login or host key, an unreachable host, and a session
    /// ending are not.
    #[test]
    fn only_a_login_sshd_dropped_before_it_began_is_retried() {
        for dropped in [
            "kex_exchange_identification: read: Connection reset by peer",
            "kex_exchange_identification: Connection closed by remote host",
            "Connection closed by 10.0.0.5 port 22",
            "Connection reset by 10.0.0.5 port 22\r\n",
            "ssh_exchange_identification: Connection closed by remote host",
        ] {
            assert!(pre_auth_drop(dropped), "{dropped}");
        }
        for final_or_other in [
            "me@box: Permission denied (publickey,password).",
            "Received disconnect from 10.0.0.5 port 22:2: Too many authentication failures\n\
             Disconnected from 10.0.0.5 port 22",
            "Host key verification failed.",
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\n\
             Host key verification failed.\nConnection closed by 10.0.0.5 port 22",
            "Connection closed by 10.0.0.5 port 22\nme@box: Permission denied (publickey).",
            "ssh: connect to host box port 22: Connection refused",
            "ssh: connect to host box port 22: Operation timed out",
            "Connection to box closed.",
            "",
        ] {
            assert!(!pre_auth_drop(final_or_other), "{final_or_other}");
            assert_eq!(retry_login(final_or_other), final_or_other.is_empty());
        }
    }

    /// One login per destination at a time, whoever holds the lock: a
    /// `flock` on its own open file, so another process waits the same way.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_second_login_to_a_destination_waits_for_the_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = login_lock(dir.path(), "me@box:22").await.expect("locked");
        let other = login_lock(dir.path(), "me@other").await;
        assert!(other.is_some(), "another destination does not wait");
        let second = login_lock(dir.path(), "me@box:22");
        tokio::pin!(second);
        let waited = tokio::time::timeout(Duration::from_millis(300), &mut second).await;
        assert!(
            waited.is_err(),
            "the second login waits while the first holds the lock"
        );
        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(5), second).await;
        assert!(second.is_ok_and(|lock| lock.is_some()), "then it goes");
        drop(other);
        let left = std::fs::read_dir(dir.path()).expect("dir").count();
        assert_eq!(left, 0, "every lock file goes with its login");
    }

    #[test]
    fn retries_back_off_with_jitter_and_stop() {
        for (retry, floor) in [(0, 250), (1, 500), (2, 1000)] {
            let delay = pre_auth_retry_delay(retry).expect("a retry").as_millis();
            assert!((floor..2 * floor).contains(&delay), "{retry}: {delay}");
        }
        assert_eq!(pre_auth_retry_delay(3), None);
    }
}
