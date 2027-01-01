//! A server of a test's own.

use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use phux_config::{AuditReads, KeepAwake};
use phux_resource::creator::Creator;
use phux_server::hub::SatelliteSource;
use phux_server::server::{
    Config, JUDGES_WITHIN, Listen, Programs, SOCKET, Settings, Start, serve,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use crate::person::configure;

/// Longer than anything here takes on a busy machine.
pub const SOON: Duration = Duration::from_secs(30);

/// Try until it gives something.
pub fn until<T>(what: &str, look: impl FnMut() -> Option<T>) -> T {
    until_within(SOON, what, look)
}

/// The same for what takes longer.
pub fn until_within<T>(most: Duration, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + most;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What a server runs as, for a test that puts another program in its place.
pub fn serving() -> PathBuf {
    crate::runner::serving(crate::runner::phux_bin().as_ref())
}

/// Where cargo built one of the programs.
pub fn built(name: &str) -> OsString {
    if name == "phux" {
        return crate::runner::phux_bin().into();
    }
    let names = ["CARGO", "NEXTEST"].map(|by| format!("{by}_BIN_EXE_{name}"));
    let binary = names.iter().find_map(std::env::var_os);
    binary.expect("cargo says where it built it")
}

/// The settings of a server that starts nothing again by itself.
pub const STAYS_ENDED: &str = "[restore]\non-start = false\n";
/// Where the server of a test has its socket, in its home.
const AT: &str = "two";

/// The server, with a home of its own and nothing of whoever runs the test.
pub fn program(home: &Path) -> Command {
    program_at(&built("phux"), home)
}

pub fn program_at(at: &OsStr, home: &Path) -> Command {
    let mut command = Command::new(at);
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("SHELL", "/bin/sh")
        // It listens where the test says and nowhere else.
        .env("PHUX_NO_AUTO_LISTEN", "1")
        // Its way to a linked computer; a test writes it.
        .env("PHUX_SSH", home.join("ssh"))
        // A home inside the temporary directory is a sandbox, which the server
        // does not guard. This one is to count as a real one.
        .env("TMPDIR", home.join("tmp"))
        // The guard is for those files too.
        .env("PHUX_UPLOAD_DIR", home.join("uploads"))
        // As if it were started in a pane of a 1.x phux.
        .env("PHUX_SOCKET", "/nowhere/phux.sock")
        .current_dir(home)
        .arg("--socket")
        .arg(home.join(AT).join(SOCKET))
        .args(["server", "--no-seed"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

/// Its answer when it is not to start.
pub fn refused(home: &Path) -> String {
    let mut child = program(home).spawn().unwrap();
    let end = Instant::now() + SOON;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= end {
            // Not to outlive the test.
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("it serves in {}", home.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut said = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(!status.success(), "it started: {said}");
    said
}

pub struct Server {
    pub home: TempDir,
    child: Child,
}

impl Server {
    pub fn new() -> Self {
        Self::at(tempfile::tempdir().unwrap())
    }

    /// One for the person whose home this is.
    pub fn at(home: TempDir) -> Self {
        let child = Self::start(home.path(), None);
        Self { home, child }
    }

    /// One that starts nothing again by itself.
    pub fn that_waits() -> Self {
        let home = tempfile::tempdir().unwrap();
        configure(home.path(), STAYS_ENDED).unwrap();
        Self::at(home)
    }

    /// One that runs a program of its own.
    pub fn run_by(home: TempDir, program: &Path) -> Self {
        let child = Self::start(home.path(), Some(program));
        Self { home, child }
    }

    /// The same, started as by launchd, which says nothing of a temporary folder.
    pub fn without_temp(home: TempDir, program: &Path) -> Self {
        let mut command = program_at(program.as_os_str(), home.path());
        command.env_remove("TMPDIR");
        let child = Self::started(home.path(), command);
        Self { home, child }
    }

    fn start(home: &Path, by: Option<&Path>) -> Child {
        let built = built("phux");
        let by = by.map_or(built.as_os_str(), Path::as_os_str);
        Self::started(home, program_at(by, home))
    }

    fn started(home: &Path, mut command: Command) -> Child {
        let socket = home.join(AT).join(SOCKET);
        drop(std::fs::remove_file(&socket));
        std::fs::create_dir_all(home.join("tmp")).unwrap();
        let child = command.stderr(Stdio::inherit()).spawn().unwrap();
        // The file is there a moment before anyone listens.
        until("a socket", || UnixStream::connect(&socket).ok());
        child
    }

    /// Where it keeps everything: in the state of its profile, which is
    /// another one for a released phux.
    pub fn dir(&self) -> PathBuf {
        let state = self.home.path().join(".local/state");
        let all = std::fs::read_dir(state).unwrap().flatten();
        let sockets = all.filter_map(|one| std::fs::read_dir(one.path().join("sockets")).ok());
        let mut dirs = sockets.flatten().map(|one| one.unwrap().path());
        let (dir, another) = (dirs.next().unwrap(), dirs.next());
        assert!(another.is_none(), "{another:?}");
        dir
    }

    /// Where the program that makes such tiles has its files.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.socket().with_extension(name)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn socket(&self) -> PathBuf {
        self.home.path().join(AT).join(SOCKET)
    }

    /// End it as the system would.
    pub fn end(&mut self) -> ExitStatus {
        self.signal(libc::SIGTERM)
    }

    /// Stop it where it is, or let it go on.
    pub fn freeze(&self, stop: bool) {
        self.send(if stop { libc::SIGSTOP } else { libc::SIGCONT });
    }

    /// The terminal it was started from is closed, or a script asks it to read
    /// its configuration.
    pub fn hang_up(&self) {
        self.send(libc::SIGHUP);
    }

    fn send(&self, signal: i32) {
        tell(&self.child, signal);
    }

    fn signal(&mut self, signal: i32) -> ExitStatus {
        self.send(signal);
        until("it ends", || self.child.try_wait().unwrap())
    }

    pub fn restart(&mut self) {
        assert!(self.end().success());
        self.again();
    }

    /// The same for one that is frozen: once it goes on, it finds all that
    /// happened meanwhile together with the word to end.
    pub fn restart_frozen(&mut self) {
        self.send(libc::SIGTERM);
        assert!(self.signal(libc::SIGCONT).success());
        self.again();
    }

    /// Start it after its end.
    pub fn again(&mut self) {
        self.child = Self::start(self.home.path(), None);
    }

    /// The same, but it has no time to say goodbye to anything.
    pub fn crash(&mut self) {
        self.signal(libc::SIGKILL);
        self.child = Self::start(self.home.path(), None);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            // Programs in it are ended too, unlike by a SIGKILL.
            self.end();
        }
    }
}

/// Whether a process is there and not only waited for.
#[cfg(target_os = "linux")]
pub fn runs(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    stat.is_ok_and(|stat| !stat.contains(") Z "))
}

/// Whether a process is there and not only waited for.
#[cfg(not(target_os = "linux"))]
pub fn runs(pid: u32) -> bool {
    let ps = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let stat = String::from_utf8_lossy(&ps.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// The server in this thread, with one more creator.
pub fn run(dir: PathBuf, more: Arc<dyn Creator>, stop: CancellationToken, judges_within: Duration) {
    let config = Config {
        creators: vec![more],
        judges_within,
        ..plain(dir, stop)
    };
    in_this_thread(serve(config)).unwrap();
}

/// What the server runs in.
pub fn in_this_thread<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// A server that runs nothing beside it and knows no other computer. It is the
/// Rust one, in this process, whatever is judged.
pub fn plain(dir: PathBuf, stop: CancellationToken) -> Config {
    crate::runner::note("the Rust server, within the test");
    let mut theirs = phux_config::Config::default();
    theirs.defaults.shell = Some("/bin/sh".to_owned());
    theirs.defaults.keep_awake = KeepAwake::Off;
    Config {
        dir,
        name: "here".to_owned(),
        engine: Arc::new(phux_terminal::TerminalEngine),
        settings: Settings::fixed(&theirs),
        creators: Vec::new(),
        programs: Programs::new(),
        interpreter: None,
        judges_within: JUDGES_WITHIN,
        plugins: None,
        linked: SatelliteSource::new(|| Ok(Vec::new())),
        ssh: "ssh".into(),
        listen: Listen::default(),
        uplinks: None,
        work_store: None,
        stop,
        again: None,
        start: Start::default(),
        audit_reads: AuditReads::Summary,
    }
}

/// Send a signal to a program that a test started and has not waited for.
pub fn tell(child: &Child, signal: i32) {
    let pid = i32::try_from(child.id()).unwrap();
    // SAFETY: a child of this process that nobody has waited for.
    #[allow(unsafe_code, reason = "kill(2) on our own child")]
    let sent = unsafe { libc::kill(pid, signal) };
    assert_eq!(sent, 0);
}
