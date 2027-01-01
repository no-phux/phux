//! Running commands on the far host over ssh, and reading its address.

use std::ffi::OsString;

use phux_client_runtime::pairing::redact_uri;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// ssh's exit status when ssh itself failed (resolution, connection,
/// authentication), as opposed to the remote command.
pub(super) const SSH_FAILED: i32 = 255;

/// A POSIX shell's "command not found".
pub(super) const COMMAND_NOT_FOUND: i32 = 127;

/// What one ssh-run command produced.
pub struct SshOutput {
    pub status: std::process::ExitStatus,
    pub(crate) stdout: String,
    pub stderr: String,
}

/// What it said may be a pairing link.
impl std::fmt::Debug for SshOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshOutput")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl SshOutput {
    /// The far end's stderr, trimmed, or the exit status when it said
    /// nothing.
    pub(super) fn failure_detail(&self) -> String {
        let detail = self.stderr.trim();
        if detail.is_empty() {
            format!("exit {}", self.status)
        } else {
            detail.to_owned()
        }
    }

    /// The failure worded with the command that failed, for the error path.
    pub(super) fn command_failure(&self, ssh_host: &str, argv: &[&str]) -> String {
        format!(
            "{} (from `ssh {ssh_host} {}`)",
            self.failure_detail(),
            argv.join(" ")
        )
    }
}

/// Run a command on the remote host over ssh (honoring `$PHUX_SSH`), with
/// `BatchMode=yes` so a missing key errors instead of prompting. `Err` means ssh
/// could not run at all.
pub(crate) fn ssh_run(ssh_host: &str, argv: &[&str]) -> Result<SshOutput, String> {
    phux_dial::network::ssh().map_err(|e| e.to_string())?;
    let program = ssh_program();
    retry_pre_auth_drops(|| {
        let output = ssh_command(&program, ssh_host, argv)
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("could not run {}: {err}", program.to_string_lossy()))?;
        Ok(SshOutput::from(output))
    })
}

/// Run `ssh_once` again, after a jittered pause, while sshd drops the login
/// before it begins (its `MaxStartups` limit), up to a few times. The
/// command never ran on the host then, so running it again is safe; ssh
/// failing silently counts, as phux on the host never exits 255.
fn retry_pre_auth_drops(
    mut ssh_once: impl FnMut() -> Result<SshOutput, String>,
) -> Result<SshOutput, String> {
    use phux_client_runtime::connection::{ssh_pre_auth_retry_delay, ssh_retry_login};
    let mut retry = 0;
    loop {
        let output = ssh_once()?;
        let dropped = output.status.code() == Some(SSH_FAILED) && ssh_retry_login(&output.stderr);
        let Some(delay) = ssh_pre_auth_retry_delay(retry).filter(|_| dropped) else {
            return Ok(output);
        };
        std::thread::sleep(delay);
        retry += 1;
    }
}

/// `ssh_run` with `stdin` piped to the remote command: how public
/// material (an enrollment CSR, the xterm-phux terminfo source) reaches the
/// far host without entering argv.
pub fn ssh_run_with_stdin(
    ssh_host: &str,
    argv: &[&str],
    stdin: &[u8],
) -> Result<SshOutput, String> {
    phux_dial::network::ssh().map_err(|e| e.to_string())?;
    let program = ssh_program();
    retry_pre_auth_drops(|| ssh_once_with_stdin(&program, ssh_host, argv, stdin))
}

fn ssh_once_with_stdin(
    program: &OsString,
    ssh_host: &str,
    argv: &[&str],
    stdin: &[u8],
) -> Result<SshOutput, String> {
    use std::io::Write as _;

    let mut child = ssh_command(program, ssh_host, argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("could not run {}: {err}", program.to_string_lossy()))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let input = child.stdin.take();
    let output = std::thread::scope(|scope| {
        let stdout = scope.spawn(|| kept(stdout));
        let stderr = scope.spawn(|| kept(stderr));
        // A remote that exits without reading is reported by its status, not
        // the broken pipe.
        if let Some(mut pipe) = input {
            let _ = pipe.write_all(stdin);
        }
        Ok::<_, std::io::Error>(std::process::Output {
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
            status: child.wait()?,
        })
    });
    output
        .map(SshOutput::from)
        .map_err(|err| format!("could not run {}: {err}", program.to_string_lossy()))
}

/// As much of each output is kept. Whoever writes there may never stop.
const KEPT: u64 = 1024 * 1024;

/// The beginning of what comes. The rest is read too, as the command would wait
/// for that.
fn kept(from: Option<impl std::io::Read>) -> Vec<u8> {
    use std::io::Read as _;
    let mut output = Vec::new();
    if let Some(mut from) = from {
        let _ = from.by_ref().take(KEPT).read_to_end(&mut output);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
    }
    output
}

/// Whether ssh may record the host key of a host it has never seen
/// (`StrictHostKeyChecking=accept-new`); a changed key is still refused.
static ACCEPT_NEW_HOST_KEYS: AtomicBool = AtomicBool::new(false);

/// Let every later ssh run in this process trust a first-seen host key:
/// `phux host add --accept-new-host-key`, for a machine whose address
/// something else already vouches for (a tailnet peer).
pub fn accept_new_host_keys() {
    ACCEPT_NEW_HOST_KEYS.store(true, Ordering::Relaxed);
}

/// `ssh -o ConnectTimeout=10 -o BatchMode=yes HOST ARGV...`, so a missing
/// key errors instead of prompting and a dead host errors instead of hanging.
pub(super) fn ssh_command(program: &OsString, ssh_host: &str, argv: &[&str]) -> Command {
    let mut command = Command::new(program);
    // Rides the master a foreground [`login`] left, or leaves one.
    command.args(phux_client_runtime::connection::ssh_batch_control_options());
    // An unroutable host fails in seconds rather than at the OS connect timeout.
    command.arg("-o").arg("ConnectTimeout=10");
    command.arg("-o").arg("BatchMode=yes");
    if ACCEPT_NEW_HOST_KEYS.load(Ordering::Relaxed) {
        command.arg("-o").arg("StrictHostKeyChecking=accept-new");
    }
    command.arg(ssh_host).args(argv);
    command
}

impl From<std::process::Output> for SshOutput {
    fn from(output: std::process::Output) -> Self {
        Self {
            status: output.status,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// Log in to `destination` once, in the foreground, so a password, 2FA or
/// hardware-key prompt reaches the person at this terminal, and keep that
/// connection as phux's ssh master.
///
/// Every later ssh run for the destination, `BatchMode` ones included, rides it
/// instead of authenticating again.
pub fn login(destination: &str) {
    use std::io::IsTerminal as _;
    if phux_dial::network::ssh().is_err() {
        return;
    }
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return;
    }
    let Some(dir) = phux_config::instance::ssh_control_dir(true) else {
        return;
    };
    let path = format!("ControlPath={}/%C", dir.display());
    let program = ssh_program();
    let alive = Command::new(&program)
        .args(["-o", &path, "-O", "check", "--", destination])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if alive {
        return;
    }
    // The prompt starts its own line, not after a reconnect countdown.
    eprint!("\r\x1b[K");
    let _ = login_command(&program, &dir, destination)
        .stdout(Stdio::null())
        .status();
}

/// The foreground login [`login`] runs, its master in `dir`.
fn login_command(program: &OsString, dir: &std::path::Path, destination: &str) -> Command {
    let mut command = Command::new(program);
    command.args(phux_client_runtime::connection::ssh_master_options(dir));
    if ACCEPT_NEW_HOST_KEYS.load(Ordering::Relaxed) {
        command.args(["-o", "StrictHostKeyChecking=accept-new"]);
    }
    // `-f` backgrounds once authenticated; `-N` runs nothing remotely.
    command.args(["-f", "-N", "--", destination]);
    command
}

/// The ssh program: `$PHUX_SSH` when set, otherwise `ssh`.
#[must_use]
pub fn ssh_program() -> OsString {
    phux_client_runtime::connection::ssh_program()
}

/// The host ssh would connect to for `destination`, from `ssh -G`, so an
/// alias with a `HostName` resolves to the machine it names. Falls back to
/// the host spelled in the destination when `ssh -G` has no answer.
#[must_use]
pub fn ssh_hostname(destination: &str) -> String {
    if phux_dial::network::ssh().is_err() {
        return destination_host(destination);
    }
    Command::new(ssh_program())
        .arg("-G")
        .arg("--")
        .arg(destination)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| parse_ssh_g_hostname(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_else(|| destination_host(destination))
}

/// The `hostname` line of `ssh -G` output.
pub(super) fn parse_ssh_g_hostname(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| line.strip_prefix("hostname "))
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
}

/// The host part of an ssh destination: `[user@]host`, `[user@]host:port`,
/// or `ssh://[user@]host[:port]`, with IPv6 brackets removed.
#[must_use]
pub fn destination_host(destination: &str) -> String {
    let rest = destination.strip_prefix("ssh://").unwrap_or(destination);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(inner) = host.strip_prefix('[') {
        return inner
            .split_once(']')
            .map_or(inner, |(host, _)| host)
            .to_owned();
    }
    if host.matches(':').count() == 1 {
        return host
            .split_once(':')
            .map_or(host, |(host, _)| host)
            .to_owned();
    }
    host.to_owned()
}

/// The destination `ssh` takes for `ssh://REST`: the bare `[user@]host`, the
/// whole URI where only a URI can say it (a port, a `%` escape), and a bare
/// IPv6 address, which an ssh URI cannot hold.
pub fn uri_destination(rest: &str) -> Result<String, String> {
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (user, host) = match rest.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, rest),
    };
    if host.is_empty() {
        return Err("ssh:// endpoint needs a host (e.g. ssh://mini)".to_owned());
    }
    if rest.contains('/') {
        return Err(format!(
            "{}: an ssh:// endpoint takes no path",
            redact_uri(&format!("ssh://{rest}"))
        ));
    }
    if let Some(bracketed) = host.strip_prefix('[') {
        let Some(address) = bracketed.strip_suffix(']') else {
            return Err(format!(
                "{}: ssh takes no port beside an IPv6 address; name the machine in \
                 ~/.ssh/config (HostName, Port) and use ssh://NAME",
                redact_uri(&format!("ssh://{rest}"))
            ));
        };
        return Ok(user.map_or_else(|| address.to_owned(), |user| format!("{user}@{address}")));
    }
    if rest.contains('%') || host.contains(':') {
        return Ok(format!("ssh://{rest}"));
    }
    Ok(rest.to_owned())
}

/// `HOST:PORT`, bracketing an IPv6 literal.
#[must_use]
pub fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A login sshd dropped before it began runs again; a refused one, or a
    /// remote command that failed, runs once.
    #[test]
    #[cfg(unix)]
    fn only_logins_sshd_dropped_before_they_began_run_again() {
        use std::os::unix::process::ExitStatusExt as _;
        let output = |code: i32, stderr: &str| SshOutput {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: String::new(),
            stderr: stderr.to_owned(),
        };
        let mut runs = 0;
        let done = retry_pre_auth_drops(|| {
            runs += 1;
            Ok(if runs < 3 {
                output(
                    SSH_FAILED,
                    "kex_exchange_identification: read: Connection reset by peer",
                )
            } else {
                output(0, "")
            })
        })
        .expect("ran");
        assert!(done.status.success());
        assert_eq!(runs, 3);

        for (code, stderr) in [
            (SSH_FAILED, "me@box: Permission denied (publickey)."),
            (SSH_FAILED, "Host key verification failed."),
            (1, "Connection closed by 10.0.0.5 port 22"),
        ] {
            let mut runs = 0;
            let _ = retry_pre_auth_drops(|| {
                runs += 1;
                Ok(output(code, stderr))
            });
            assert_eq!(runs, 1, "{stderr}");
        }
    }

    /// Pins what a real sshd taught: `yes` over a stale socket leaves a
    /// login running for good, and a user `LocalForward` on the master makes
    /// every later run log in again.
    #[test]
    fn the_login_takes_over_a_stale_socket_and_forwards_nothing() {
        let command = login_command(&"ssh".into(), std::path::Path::new("/tmp/x"), "me@box");
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        for option in [
            "ControlPath=/tmp/x/%C",
            "ControlMaster=auto",
            "ClearAllForwardings=yes",
            "ConnectTimeout=10",
        ] {
            assert!(args.iter().any(|arg| arg == option), "{option}: {args:?}");
        }
        assert!(
            !args.iter().any(|arg| arg == "BatchMode=yes"),
            "it may prompt"
        );
        assert!(args.ends_with(&["-f", "-N", "--", "me@box"].map(str::to_owned)));
    }

    #[test]
    fn an_ssh_endpoint_becomes_a_destination_ssh_takes() {
        for (rest, destination) in [
            ("mini", "mini"),
            ("me@mini/", "me@mini"),
            ("me@mini:2222", "ssh://me@mini:2222"),
            ("m%65@mini", "ssh://m%65@mini"),
            ("me@[::1]", "me@::1"),
            ("[fe80::1]", "fe80::1"),
        ] {
            assert_eq!(uri_destination(rest).as_deref(), Ok(destination), "{rest}");
        }
        for rest in ["", "me@", "/", "mini/home", "[::1]:22"] {
            assert!(uri_destination(rest).is_err(), "{rest}");
        }
    }

    /// A batch run against an unroutable host gives up, never hangs.
    #[test]
    fn batch_runs_bound_the_connect() {
        let command = ssh_command(&"ssh".into(), "me@box", &["phux", "ls"]);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect();
        assert!(
            args.iter().any(|arg| arg == "ConnectTimeout=10"),
            "{args:?}"
        );
    }
}
