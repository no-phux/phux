//! Staging and validating the replacement binary before the irreversible
//! re-exec (ADR-0032): pin a private snapshot, then probe it with
//! `--version` / `config check` and refuse a dev/release build-kind change.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read as _, Seek as _};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use phux_config::instance::{BuildKind, PROBE_BUILD_KIND_ENV, PROBE_UPGRADE_BLOB_ENV, build_kind};

use super::{FdFlagsGuard, UPGRADE_SNAPSHOT_DIR, UPGRADE_SOURCE_EXE, UpgradeError};
use crate::runtime::delegation;
use crate::upgrade::blob::{PREFLIGHT_PASSED, READS_ENGINES, StateBlob};

/// The most one probe may take. The server's runtime waits on it, so a hung
/// candidate costs this much; a healthy one answers in moments, and only the
/// blob preflight scales with the server, parsing every pane's scrollback.
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const PROBE_POLL: Duration = Duration::from_millis(5);
/// How long a killed candidate has to be reaped before it is abandoned.
const PROBE_REAP_GRACE: Duration = Duration::from_secs(2);
/// Doubling from 1ms, the delay that ends the transient-failure retries.
const PROBE_RETRY_LIMIT: Duration = Duration::from_millis(500);
/// What is kept of each output stream: a build kind, a verdict, a diagnostic.
const MAX_PROBE_OUTPUT: u64 = 1024 * 1024;

/// A private executable snapshot copied from one opened source inode, so the
/// installed path cannot be swapped between copy and validation. Re-exec
/// uses the installed path while it still matches: macOS Application
/// Firewall allowlists by path, and a deleted tempfile never can be.
#[derive(Debug)]
pub(crate) struct PinnedExecutable {
    pub(crate) path: PathBuf,
    pub(crate) source_path: PathBuf,
    pub(crate) dir: tempfile::TempDir,
}

impl PinnedExecutable {
    pub(super) fn open(path: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

        let mut source = std::fs::File::open(path)?;
        let mode = source.metadata()?.permissions().mode();
        let dir = tempfile::Builder::new().prefix("phux-upgrade-").tempdir()?;
        let pinned = match enclosing_app(path) {
            // A bundle's executable is signed together with its Info.plist and
            // sealed resources: copied out alone, macOS kills it on exec with
            // SIGKILL ("invalid Info.plist"). Snapshot the bundle around it.
            Some(app) => {
                let copy = dir.path().join(app.file_name().unwrap_or_default());
                copy_bundle(app, &copy, path)?;
                copy.join(path.strip_prefix(app).unwrap_or(path))
            }
            None => dir.path().join("phux"),
        };
        let mut target = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(mode)
            .open(&pinned)?;
        std::io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        drop(target);
        Ok(Self {
            path: pinned,
            source_path: path.to_path_buf(),
            dir,
        })
    }

    /// Path to `execve`: the installed source, so the running image is a
    /// path operators can allowlist. The snapshot stays for validation; if
    /// the source no longer matches, refuse rather than exec the tempfile.
    pub(crate) fn exec_path(&self) -> std::io::Result<&Path> {
        if files_have_same_bytes(&self.source_path, &self.path)? {
            Ok(self.source_path.as_path())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "installed binary changed after validation; aborting upgrade so the old image keeps serving",
            ))
        }
    }
}

/// The `.app` holding `exe` when it is a bundle's `Contents/MacOS` executable.
fn enclosing_app(exe: &Path) -> Option<&Path> {
    let macos = exe.parent().filter(|dir| dir.ends_with("Contents/MacOS"))?;
    let app = macos.parent()?.parent()?;
    app.extension()
        .is_some_and(|ext| ext == "app")
        .then_some(app)
}

/// Copy the bundle `src` to `dst`, all but `exe`, which the caller copies
/// from the inode it already opened.
fn copy_bundle(src: &Path, dst: &Path, exe: &Path) -> std::io::Result<()> {
    std::fs::create_dir(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_bundle(&from, &to, exe)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from)?, &to)?;
        } else if from != exe {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Remove the private executable snapshot after a successful re-exec. Unix
/// keeps the mapped image alive after unlink. `dir` is the snapshot directory
/// the upgrading image handed down (see [`InheritedUpgradeEnv`]).
pub(crate) fn cleanup_executable_snapshot(dir: Option<&Path>) {
    let Some(path) = dir else {
        return;
    };
    let is_ours = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("phux-upgrade-"))
        && path.parent() == Some(std::env::temp_dir().as_path());
    if is_ours {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Pin and validate the replacement image before any descriptor flag changes.
/// A broken replacement binary must leave the old process's descriptor policy
/// untouched.
pub(crate) fn pin_validated_executable(
    inherited_source: Option<&Path>,
) -> Result<PinnedExecutable, UpgradeError> {
    // An image upgraded from a pre-#1111 server inherited its
    // `current_exe` verbatim, ` (deleted)` suffix included.
    let source_exe = inherited_source
        .map_or_else(phux_config::instance::running_executable, |path| {
            Ok(phux_config::instance::without_deleted_suffix(path))
        })?;
    // On macOS re-exec through the server bundle's `Current` path when it holds
    // the installed build, never a version directory or a CLI binary, so the
    // privacy grants given to `phux Server` keep applying.
    let source_exe = phux_config::server_bundle::server_executable(source_exe);
    let executable = PinnedExecutable::open(&source_exe)?;
    validate_binary(&executable.path)?;
    Ok(executable)
}

/// The upgrade handoff a resumed image inherits through its environment.
/// The `PHUX_UPGRADE_*` variables are consumed only by a `--resume` start
/// and then removed, so they never leak into panes and steer an unrelated
/// server started from one onto the wrong binary.
#[derive(Debug)]
pub(crate) struct InheritedUpgradeEnv {
    /// Installed executable the next upgrade pins instead of `current_exe`.
    pub(crate) source_exe: Option<PathBuf>,
    /// The previous image's private executable snapshot directory.
    pub(crate) snapshot_dir: Option<PathBuf>,
    /// The privacy statuses this process started with, before any re-exec.
    pub(crate) privacy_at_start: Option<String>,
}

impl InheritedUpgradeEnv {
    /// Nothing inherited: every cold start.
    pub(crate) const fn none() -> Self {
        Self {
            source_exe: None,
            snapshot_dir: None,
            privacy_at_start: None,
        }
    }

    /// Read the handoff variables once and remove them from this process's
    /// environment, so nothing this image later spawns can inherit them.
    pub(crate) fn take_from_env() -> Self {
        let inherited = Self {
            source_exe: std::env::var_os(UPGRADE_SOURCE_EXE).map(PathBuf::from),
            snapshot_dir: std::env::var_os(UPGRADE_SNAPSHOT_DIR).map(PathBuf::from),
            privacy_at_start: std::env::var(phux_resource::handoff_env::PRIVACY_AT_START_ENV).ok(),
        };
        for key in crate::upgrade::HANDOFF_ENV_VARS {
            if std::env::var_os(key).is_some() {
                // SAFETY: std serializes its own environment access, so the
                // only hazard is a concurrent libc `getenv` on another thread.
                // Both callers run from `phux server` before the blocking
                // pool, signal handlers, or log-rotation task exist; the
                // tracing-appender worker never reads the environment.
                unsafe { std::env::remove_var(key) };
            }
        }
        inherited
    }
}

/// Everything the re-exec'd image must inherit needs `FD_CLOEXEC` cleared: the
/// blob, the listener, every descriptor a kind's cut carries (a Terminal's
/// PTY master), and every delegated socket.
pub(super) fn clear_inherited_cloexec(
    blob_fd: RawFd,
    listener_fd: RawFd,
    blob: &StateBlob,
    cuts: &[Box<dyn crate::runtime::upgrade::kinds::UpgradeCut>],
) -> Result<FdFlagsGuard, UpgradeError> {
    let mut fd_flags = FdFlagsGuard::new();
    fd_flags.clear_cloexec(blob_fd)?;
    fd_flags.clear_cloexec(listener_fd)?;
    for fd in cuts.iter().flat_map(|cut| cut.inherited_fds(blob)) {
        fd_flags.clear_cloexec(fd)?;
    }
    for delegation in &blob.delegations {
        fd_flags.clear_cloexec(delegation::carried_fd(delegation))?;
    }
    Ok(fd_flags)
}

pub(super) fn validate_binary(exe: &Path) -> Result<(), UpgradeError> {
    probe_binary(exe, &["--version"])?;
    probe_binary(exe, &["config", "check"])?;
    refuse_build_kind_change(exe)
}

/// Ask the candidate to read the staged blob, leaving the file rewound for
/// the real resume. A resume failure kills every pane, so this is the check
/// that matters most; a candidate that predates it ignores the variable,
/// answers `--version`, and proceeds as upgrades always did. Gives whether it
/// goes on from whole engines.
pub(crate) fn preflight_blob(exe: &Path, blob: &mut File) -> Result<bool, UpgradeError> {
    let output = probe_output(
        Command::new(exe)
            .arg("--version")
            .env(PROBE_UPGRADE_BLOB_ENV, "1"),
        Some(blob),
    )?;
    blob.rewind()?;
    if output.status.success() {
        let said = String::from_utf8_lossy(&output.stdout);
        if !said.contains(PREFLIGHT_PASSED) {
            tracing::warn!("upgrade candidate predates the blob preflight; resuming unverified");
        }
        return Ok(said.contains(READS_ENGINES));
    }
    Err(UpgradeError::Validation(format!(
        "{} cannot resume this server: {}",
        exe.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

/// Keep a server on its kind of build across a hot swap.
///
/// The swap re-execs whatever sits at the installed path, so a dev build
/// copied over the installed binary would otherwise become the production
/// server with every live pane in it. A deliberate switch is a restart, not
/// an upgrade.
fn refuse_build_kind_change(exe: &Path) -> Result<(), UpgradeError> {
    let output = probe_output(
        Command::new(exe)
            .arg("--version")
            .env(PROBE_BUILD_KIND_ENV, "1"),
        None,
    )?;
    let candidate = output
        .status
        .success()
        .then(|| BuildKind::parse(&String::from_utf8_lossy(&output.stdout)))
        .flatten();
    upgrade_kind_refusal(build_kind(), candidate).map_or(Ok(()), |reason| {
        Err(UpgradeError::Validation(format!(
            "{reason}: {}. To switch deliberately, stop this server and start the other build",
            exe.display()
        )))
    })
}

/// Why a server of kind `current` must not re-exec into `candidate`
/// (`None`: a binary that predates the build-kind probe).
pub(super) fn upgrade_kind_refusal(
    current: BuildKind,
    candidate: Option<BuildKind>,
) -> Option<String> {
    let refused = match (current, candidate) {
        (BuildKind::Dev, _) | (BuildKind::Release, Some(BuildKind::Release)) => false,
        (_, Some(BuildKind::Dev)) | (BuildKind::Release, _) => true,
        (BuildKind::Local, _) => false,
    };
    refused.then(|| {
        let target = candidate.map_or("an unidentified build", |kind| match kind {
            BuildKind::Dev => "a dev build",
            BuildKind::Local => "a local build",
            BuildKind::Release => "a release build",
        });
        format!(
            "refusing to hot-swap a {} server into {target}",
            current.as_str()
        )
    })
}

/// Run a probe of the snapshot, bounded by [`PROBE_TIMEOUT`]. `stdin` is the
/// file the candidate reads, closed when `None`.
fn probe_output(command: &mut Command, stdin: Option<&mut File>) -> Result<Output, UpgradeError> {
    probe_within(command, stdin, PROBE_TIMEOUT)
}

/// [`probe_output`] with a budget for the whole probe, retries included; a
/// candidate past it is killed and the upgrade refused. Retries briefly on
/// ETXTBSY (another thread's `fork` can hold the write descriptor for an
/// instant) and on macOS's first-exec AMFI SIGKILL of a freshly copied file.
pub(super) fn probe_within(
    command: &mut Command,
    mut stdin: Option<&mut File>,
    timeout: Duration,
) -> Result<Output, UpgradeError> {
    let deadline = Instant::now() + timeout;
    let mut delay = Duration::from_millis(1);
    loop {
        let attempt = run_probe(command, stdin.as_deref_mut(), deadline);
        if delay >= PROBE_RETRY_LIMIT || !is_transient_probe_failure(&attempt) {
            return attempt.map_err(|error| probe_error(command, timeout, error));
        }
        std::thread::sleep(delay);
        delay *= 2;
    }
}

/// One attempt. Each starts `stdin` from the top: the descriptor shares its
/// offset with the child, so a killed attempt leaves it wherever it stopped.
///
/// Output goes to unlinked files rather than pipes, so a child that writes
/// without bound cannot block on a full pipe, and a descendant that inherits
/// them cannot hold the probe open after the child exits.
fn run_probe(
    command: &mut Command,
    stdin: Option<&mut File>,
    deadline: Instant,
) -> std::io::Result<Output> {
    match stdin {
        Some(file) => {
            file.rewind()?;
            command.stdin(file.try_clone()?);
        }
        None => {
            command.stdin(Stdio::null());
        }
    }
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = command
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()?;
    let status = wait_until(&mut child, deadline)?;
    Ok(Output {
        status,
        stdout: read_probe_output(&mut stdout)?,
        stderr: read_probe_output(&mut stderr)?,
    })
}

/// Wait for `child`, killing it by its own PID at `deadline` (or if it can no
/// longer be polled) and reaping it so a hung candidate leaves no zombie. Only
/// the child is killed; a descendant it started survives.
fn wait_until(child: &mut Child, deadline: Instant) -> std::io::Result<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(PROBE_POLL),
            outcome => {
                let _ = child.kill();
                let reaped =
                    reaped_within(PROBE_REAP_GRACE, || !matches!(child.try_wait(), Ok(None)));
                if !reaped {
                    tracing::warn!(
                        pid = child.id(),
                        "upgrade candidate outlived SIGKILL; leaving it unreaped"
                    );
                }
                return Err(outcome
                    .err()
                    .unwrap_or_else(|| std::io::ErrorKind::TimedOut.into()));
            }
        }
    }
}

/// Poll `gone` for `grace`. A blocking `wait` here would hand the deadline
/// back: a child stuck in the kernel (an `exec` on a hung filesystem) ignores
/// `SIGKILL` until it returns, and the server would never lift its seal.
pub(super) fn reaped_within(grace: Duration, mut gone: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + grace;
    loop {
        if gone() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(PROBE_POLL);
    }
}

fn read_probe_output(file: &mut File) -> std::io::Result<Vec<u8>> {
    file.rewind()?;
    let mut bytes = Vec::new();
    file.take(MAX_PROBE_OUTPUT).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn is_transient_probe_failure(attempt: &std::io::Result<Output>) -> bool {
    match attempt {
        Ok(output) => killed_by_signature_race(output),
        Err(error) => error.kind() == std::io::ErrorKind::ExecutableFileBusy,
    }
}

/// A timeout is the candidate's failure, not the host's: name the probe.
fn probe_error(command: &Command, timeout: Duration, error: std::io::Error) -> UpgradeError {
    if error.kind() != std::io::ErrorKind::TimedOut {
        return error.into();
    }
    let args: Vec<_> = command.get_args().map(OsStr::to_string_lossy).collect();
    UpgradeError::Validation(format!(
        "`{} {}` did not answer within {timeout:?}",
        command.get_program().to_string_lossy(),
        args.join(" "),
    ))
}

/// Whether `output` looks like the macOS first-exec code-signature race
/// (SIGKILL, no output at all) rather than a deliberate kill.
#[cfg(target_os = "macos")]
fn killed_by_signature_race(output: &std::process::Output) -> bool {
    use std::os::unix::process::ExitStatusExt as _;
    output.status.signal() == Some(9) && output.stdout.is_empty() && output.stderr.is_empty()
}

#[cfg(not(target_os = "macos"))]
const fn killed_by_signature_race(_output: &std::process::Output) -> bool {
    false
}

fn probe_binary(exe: &Path, args: &[&str]) -> Result<(), UpgradeError> {
    let output = probe_output(Command::new(exe).args(args), None)?;
    if output.status.success() {
        return Ok(());
    }
    // `config check` prints what it finds on stdout, and may warn on stderr.
    let printed = [&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes));
    let parts: Vec<_> = (printed.iter())
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    let detail = parts.join("\n");
    Err(UpgradeError::Validation(if detail.is_empty() {
        format!(
            "`{} {}` exited with {}",
            exe.display(),
            args.join(" "),
            output.status
        )
    } else {
        format!("`{} {}` failed: {detail}", exe.display(), args.join(" "))
    }))
}

fn files_have_same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    have_same_bytes(&std::fs::File::open(a)?, &std::fs::File::open(b)?)
}

/// Whether two files that were just opened are the same to the end.
pub(crate) fn have_same_bytes(
    mut fa: &std::fs::File,
    mut fb: &std::fs::File,
) -> std::io::Result<bool> {
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let mut ba = [0_u8; 8192];
    let mut bb = [0_u8; 8192];
    loop {
        let na = fa.read(&mut ba)?;
        let nb = fb.read(&mut bb)?;
        if na != nb || ba[..na] != bb[..na] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}
