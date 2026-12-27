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
use phux_server::server2::{
    Config, JUDGES_WITHIN, Listen, Programs, SOCKET, Settings, Start, serve,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

/// Longer than anything here takes on a busy machine.
pub const SOON: Duration = Duration::from_secs(30);

/// Try until it gives something.
pub fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + SOON;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Where cargo built one of the programs.
pub fn built(name: &str) -> OsString {
    let names = ["CARGO", "NEXTEST"].map(|by| format!("{by}_BIN_EXE_{name}"));
    let binary = names.iter().find_map(std::env::var_os);
    binary.expect("cargo says where it built it")
}

/// The program, with a home of its own and nothing of whoever runs the test.
pub fn program(home: &Path, dir: &Path) -> Command {
    program_at(&built("phux2-server"), home, dir)
}

fn program_at(at: &OsStr, home: &Path, dir: &Path) -> Command {
    let mut command = Command::new(at);
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("SHELL", "/bin/sh")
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
        .arg("--dir")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

/// Its answer when it is not to start.
pub fn refused(home: &Path, dir: &Path) -> String {
    let mut child = program(home, dir).spawn().unwrap();
    let end = Instant::now() + SOON;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= end {
            // Not to outlive the test.
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("it serves in {}", dir.display());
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

    /// One that runs a program of its own.
    pub fn run_by(home: TempDir, program: &Path) -> Self {
        let child = Self::start(home.path(), Some(program));
        Self { home, child }
    }

    fn start(home: &Path, by: Option<&Path>) -> Child {
        let dir = home.join("two");
        drop(std::fs::remove_file(dir.join(SOCKET)));
        let built = built("phux2-server");
        let by = by.map_or(built.as_os_str(), Path::as_os_str);
        std::fs::create_dir_all(home.join("tmp")).unwrap();
        let mut command = program_at(by, home, &dir);
        let child = command.stderr(Stdio::inherit()).spawn().unwrap();
        // The file is there a moment before anyone listens.
        until("a socket", || UnixStream::connect(dir.join(SOCKET)).ok());
        child
    }

    pub fn dir(&self) -> PathBuf {
        self.home.path().join("two")
    }

    /// Where the program that makes such tiles has its files.
    pub fn beside(&self, name: &str) -> PathBuf {
        let of = SOCKET.strip_suffix(".sock").unwrap();
        self.dir().join(format!("{of}.{name}"))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn socket(&self) -> PathBuf {
        self.dir().join(SOCKET)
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

/// A 2.0 server in this thread, with one more creator.
pub fn run(dir: PathBuf, more: Arc<dyn Creator>, stop: CancellationToken, judges_within: Duration) {
    let config = Config {
        creators: vec![more],
        judges_within,
        ..plain(dir, stop)
    };
    in_this_thread(serve(config)).unwrap();
}

/// What a 2.0 server runs in.
pub fn in_this_thread<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// A server that runs nothing beside it and knows no other computer.
pub fn plain(dir: PathBuf, stop: CancellationToken) -> Config {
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
        judges_within: JUDGES_WITHIN,
        plugins: None,
        linked: SatelliteSource::new(|| Ok(Vec::new())),
        ssh: "ssh".into(),
        listen: Listen::default(),
        uplinks: None,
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
