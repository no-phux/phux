//! What qualification and the demo share: an environment with nothing of
//! this machine's phux in it, processes this run owns (stopped by their own
//! PID, never by name or port), and waiting for a socket.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use anyhow::{Result, anyhow};

/// An environment built from nothing (`env -i ...`): only what is listed,
/// plus the GPU selection a hosted runner needs when it is set.
#[derive(Debug, Clone, Default)]
pub(crate) struct Clean(pub(crate) Vec<(String, String)>);

impl Clean {
    pub(crate) fn new(pairs: &[(&str, String)]) -> Self {
        let mut env: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        for key in ["VK_DRIVER_FILES", "WGPU_BACKEND"] {
            if let Ok(value) = std::env::var(key)
                && !value.is_empty()
            {
                env.push((key.to_owned(), value));
            }
        }
        Self(env)
    }

    /// This environment with `pairs` added (later values win, as `env`).
    #[must_use]
    pub(crate) fn with(&self, pairs: &[(&str, String)]) -> Self {
        let mut env = self.0.clone();
        env.extend(pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())));
        Self(env)
    }

    /// `argv` in exactly this environment; the program is found on its PATH.
    pub(crate) fn command<S: AsRef<str>>(&self, argv: &[S]) -> Command {
        let mut command = Command::new(argv[0].as_ref());
        command.args(argv[1..].iter().map(AsRef::as_ref));
        command.env_clear();
        for (k, v) in &self.0 {
            command.env(k, v);
        }
        command
    }
}

/// Whether `name` is on this process's PATH (`command -v`).
pub(crate) fn which(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            std::fs::metadata(dir.join(name))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

/// stdout and stderr into `log` (`>log 2>&1`).
pub(crate) fn logged(command: &mut Command, log: &Path) -> Result<()> {
    let file = File::create(log).map_err(|e| anyhow!(format!("{}: {e}", log.display())))?;
    command
        .stdout(file.try_clone()?)
        .stderr(file)
        .stdin(Stdio::null());
    Ok(())
}

/// A child this run started; dropping it sends SIGTERM to that PID and reaps it.
#[derive(Debug)]
pub(crate) struct Owned {
    pub(crate) child: Option<Child>,
}

impl Owned {
    pub(crate) fn spawn(mut command: Command) -> Result<Self> {
        let child = command
            .spawn()
            .map_err(|e| anyhow!(format!("{}: {e}", command.get_program().to_string_lossy())))?;
        Ok(Self { child: Some(child) })
    }

    /// Whether it is still running (`kill -0`).
    pub(crate) fn alive(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// `kill PID; wait PID`.
    pub(crate) fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Ok(pid) = i32::try_from(child.id()) {
                let _ = kill(Pid::from_raw(pid), Signal::SIGTERM);
            }
            let _ = child.wait();
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Poll `ready` every `interval` up to `tries` times; `check` may fail early.
pub(crate) fn poll(
    tries: u32,
    interval: Duration,
    mut ready: impl FnMut() -> bool,
    mut check: impl FnMut() -> Result<()>,
) -> Result<bool> {
    for _ in 0..tries {
        if ready() {
            return Ok(true);
        }
        check()?;
        std::thread::sleep(interval);
    }
    Ok(ready())
}

/// Start `phux --socket SOCKET server --session SESSION` in `clean`,
/// logging to `log`, and wait for it to listen. `fail` words its errors.
pub(crate) fn serve(
    clean: &Clean,
    phux: &Path,
    socket: &Path,
    session: &str,
    log: &Path,
    fail: impl Fn(String) -> anyhow::Error,
) -> Result<Owned> {
    let mut command = clean.command(&[phux.display().to_string()]);
    command
        .arg("--socket")
        .arg(socket)
        .args(["server", "--session", session]);
    logged(&mut command, log)?;
    let mut server = Owned::spawn(command)?;
    let listening = poll(
        150,
        Duration::from_millis(100),
        || is_socket(socket),
        || {
            if server.alive() {
                Ok(())
            } else {
                Err(fail(format!("the server exited: {}", cat(log))))
            }
        },
    )?;
    if !listening {
        return Err(fail("the server never listened".to_owned()));
    }
    Ok(server)
}

/// Run to completion; a nonzero status ends the run with it (`set -e`).
/// `fail` words a command that cannot start.
pub(crate) fn checked(mut command: Command, fail: impl Fn(String) -> anyhow::Error) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| fail(format!("{}: {e}", command.get_program().to_string_lossy())))?;
    match shell_code(status) {
        0 => Ok(()),
        code => Err(crate::cli::Exit(u8::try_from(code).unwrap_or(1)).into()),
    }
}

/// Whether `path` is a Unix socket (`[[ -S path ]]`).
pub(crate) fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

/// A file's text, or nothing (`$(cat file)`).
pub(crate) fn cat(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim_end_matches('\n')
        .to_owned()
}

/// `$(cd "$(dirname p)" && pwd)/$(basename p)`: the directory made
/// absolute and physical, the name kept.
pub(crate) fn absolute(path: &str) -> Result<PathBuf> {
    let path = Path::new(path);
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let dir = dir
        .canonicalize()
        .map_err(|e| anyhow!(format!("{}: {e}", dir.display())))?;
    Ok(dir.join(path.file_name().unwrap_or_default()))
}

/// A status as the shell reports it: the code, or 128 plus the signal.
pub(crate) fn shell_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}
