//! Running a command as `subprocess.run` did: an optional deadline that
//! kills the child, optional captured text output and standard input, and
//! a seam ([`Runner`]) tests script instead of starting processes.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// One command to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Cmd {
    pub(crate) argv: Vec<String>,
    pub(crate) cwd: Option<PathBuf>,
    /// Variables set over the inherited environment (or over nothing, with `clear_env`).
    pub(crate) env: Vec<(String, String)>,
    pub(crate) clear_env: bool,
    /// Text for standard input; `None` inherits it.
    pub(crate) input: Option<String>,
    pub(crate) timeout: Option<Duration>,
    /// Capture stdout and stderr as text (`capture_output=True, text=True`).
    pub(crate) capture: bool,
    /// A nonzero status is an error (`check=True`).
    pub(crate) check: bool,
}

impl Cmd {
    pub(crate) fn new<S: AsRef<str>>(argv: &[S]) -> Self {
        Self {
            argv: argv.iter().map(|s| s.as_ref().to_owned()).collect(),
            ..Self::default()
        }
    }

    #[must_use]
    pub(crate) const fn timeout(mut self, seconds: u64) -> Self {
        self.timeout = Some(Duration::from_secs(seconds));
        self
    }

    #[must_use]
    pub(crate) const fn capture(mut self) -> Self {
        self.capture = true;
        self
    }

    #[must_use]
    pub(crate) const fn check(mut self) -> Self {
        self.check = true;
        self
    }

    #[must_use]
    pub(crate) fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    #[must_use]
    pub(crate) fn env(mut self, key: &str, value: impl Into<String>) -> Self {
        self.env.push((key.to_owned(), value.into()));
        self
    }

    #[must_use]
    pub(crate) fn input(mut self, text: impl Into<String>) -> Self {
        self.input = Some(text.into());
        self
    }

    /// The value this command sets for `key`, if any.
    #[cfg(test)]
    pub(crate) fn env_value(&self, key: &str) -> Option<&str> {
        self.env
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// A finished command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Output {
    pub(crate) status: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Output {
    /// A success that printed `stdout`.
    #[cfg(test)]
    pub(crate) fn ok(stdout: impl Into<String>) -> Self {
        Self {
            status: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }
}

/// Why a command did not finish well.
#[derive(Debug)]
pub(crate) enum RunError {
    /// It could not start.
    Spawn(String),
    /// `check` and a nonzero status (`CalledProcessError`).
    Status(Output),
    /// Past its deadline, and killed (`TimeoutExpired`).
    Timeout(Duration),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "could not start: {e}"),
            Self::Status(out) => write!(f, "exited {}\n{}", out.status, out.stderr.trim()),
            Self::Timeout(d) => write!(f, "timed out after {}s", d.as_secs()),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs commands; tests supply a scripted one.
pub(crate) trait Runner {
    fn run(&mut self, cmd: &Cmd) -> Result<Output, RunError>;

    /// Run, naming the command in any failure.
    fn must(&mut self, cmd: &Cmd) -> anyhow::Result<Output> {
        anyhow::Context::with_context(self.run(cmd), || cmd.argv.join(" "))
    }
}

/// Real processes.
#[derive(Debug, Default)]
pub(crate) struct System;

impl Runner for System {
    fn run(&mut self, cmd: &Cmd) -> Result<Output, RunError> {
        run(cmd)
    }
}

fn reader<R: Read + Send + 'static>(stream: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Wait for `child`, killing it at `deadline`.
pub(crate) fn wait(child: &mut Child, timeout: Option<Duration>) -> Result<i32, RunError> {
    let deadline = timeout.map(|t| (Instant::now() + t, t));
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| RunError::Spawn(e.to_string()))?
        {
            return Ok(exit_code(status));
        }
        if let Some((at, limit)) = deadline
            && Instant::now() >= at
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunError::Timeout(limit));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// A status as Python reports it: the exit code, or minus the signal.
pub(crate) fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    status
        .code()
        .or_else(|| status.signal().map(|s| -s))
        .unwrap_or(-1)
}

/// Run `cmd` for real.
pub(crate) fn run(cmd: &Cmd) -> Result<Output, RunError> {
    let (program, args) = cmd
        .argv
        .split_first()
        .ok_or_else(|| RunError::Spawn("an empty command".into()))?;
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = &cmd.cwd {
        command.current_dir(dir);
    }
    if cmd.clear_env {
        command.env_clear();
    }
    command.envs(cmd.env.iter().map(|(k, v)| (k, v)));
    command.stdin(if cmd.input.is_some() {
        Stdio::piped()
    } else {
        Stdio::inherit()
    });
    if cmd.capture {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|e| RunError::Spawn(e.to_string()))?;
    if let (Some(text), Some(mut stdin)) = (&cmd.input, child.stdin.take()) {
        let text = text.clone();
        thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let (out, err) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let status = wait(&mut child, cmd.timeout)?;
    let output = Output {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    };
    if cmd.check && status != 0 {
        return Err(RunError::Status(output));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_checks_and_times_out() {
        let out = run(&Cmd::new(&["/bin/cat"]).input("hi").capture()).unwrap();
        assert_eq!(out.stdout, "hi");
        let failed = run(&Cmd::new(&["/usr/bin/false"]).capture().check());
        assert!(matches!(
            failed,
            Err(RunError::Status(Output { status: 1, .. }))
        ));
        let mut cmd = Cmd::new(&["/bin/sleep", "5"]);
        cmd.timeout = Some(Duration::from_millis(100));
        assert!(matches!(run(&cmd), Err(RunError::Timeout(_))));
    }
}
