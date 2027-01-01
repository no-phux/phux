//! The new program may find that it can not take over, and then it becomes the
//! one before again, with everything that runs. That one is another server than
//! the one that was asked, so only its program tells the two apart.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use phux_client::explain::server_pid;
use phux_resource::proc_query::{process_argv, process_executable};

use crate::commands::update::apply::BACKUP_DIR;
use crate::commands::update::server_bundle::version_of;

/// What the new program writes into the log before its reason.
const CAN_NOT: &str = "this program can't take over: ";

/// As much of the log as is read.
const LONGEST: u64 = 64 * 1024;

/// The log of the servers that nobody gave another one, from where it ended
/// when this was made.
pub(super) struct Log {
    path: PathBuf,
    from: u64,
}

impl Log {
    pub(super) fn now() -> Self {
        Self::of(phux_config::instance::server_log_path())
    }

    fn of(path: PathBuf) -> Self {
        let from = std::fs::metadata(&path).map_or(0, |file| file.len());
        Self { path, from }
    }

    /// The last reason in it since then.
    fn why(&self) -> Option<String> {
        let mut file = std::fs::File::open(&self.path).ok()?;
        let len = file.metadata().ok()?.len();
        // One that is shorter now was begun anew.
        let from = if len < self.from { 0 } else { self.from };
        let from = from.max(len.saturating_sub(LONGEST));
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut new = Vec::new();
        file.take(LONGEST).read_to_end(&mut new).ok()?;
        let new = String::from_utf8_lossy(&new);
        let why = new
            .lines()
            .rev()
            .find_map(|line| line.split_once(CAN_NOT))?;
        let why = why.1.trim();
        (!why.is_empty()).then(|| why.to_owned())
    }
}

/// What to tell of the server on `socket`, if it runs the program that an
/// update put aside, and not the one that is installed.
pub(super) fn went_back(socket: &Path, log: &Log) -> Option<String> {
    let pid = server_pid(socket)?;
    let bundle = phux_config::server_bundle::root();
    is_put_aside(&program_of(pid)?, bundle.as_deref()).then(|| told(log.why()))
}

/// The program that runs there. What it was called when it started counts only
/// where the system tells no more: whoever starts it writes there what they
/// like, and the name of the one before may have stayed.
fn program_of(pid: i32) -> Option<PathBuf> {
    let called = || process_argv(pid)?.into_iter().next().map(PathBuf::from);
    process_executable(pid).or_else(called)
}

fn told(why: Option<String>) -> String {
    let why = why.unwrap_or_else(|| "its log says why".to_owned());
    format!("the new program could not take over, and the server went on with the old one: {why}")
}

/// Whether `program` is where an update keeps the one that it replaced: beside
/// the new one, or on a Mac as a version that is not the current one. On Linux
/// it may be one that only the server itself still has.
fn is_put_aside(program: &Path, bundle: Option<&Path>) -> bool {
    if cfg!(target_os = "linux") && program.to_string_lossy().ends_with(" (deleted)") {
        return true;
    }
    let folder = program.parent().and_then(Path::file_name);
    if folder.is_some_and(|name| name == BACKUP_DIR) {
        return true;
    }
    let other = |root: &Path| {
        let current = std::fs::read_link(root.join("Versions/Current")).ok()?;
        let version = version_of(root, program)?;
        // Its server is started by the name `Current`, and is the one that it leads to.
        Some(version != "Current" && version.as_os_str() != current.as_os_str())
    };
    bundle.and_then(other) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_program_that_was_put_aside_is_known() -> Tested {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for version in ["v1", "v2"] {
            std::fs::create_dir_all(root.join("Versions").join(version))?;
        }
        std::os::unix::fs::symlink("v2", root.join("Versions/Current"))?;
        let is = |program: &str| is_put_aside(&root.join(program), Some(&root));
        assert!(is("bin/.phux-update-backup/phux"));
        assert!(!is("bin/phux"));
        // The next update took it away, and it still runs there.
        assert_eq!(is("bin/phux (deleted)"), cfg!(target_os = "linux"));
        assert!(is("Versions/v1/phux Server.app/Contents/MacOS/phux"));
        assert!(!is("Versions/v2/phux Server.app/Contents/MacOS/phux"));
        // The installer and every update start it by that name.
        assert!(!is("Versions/Current/phux Server.app/Contents/MacOS/phux"));
        Ok(())
    }

    /// As after an update that worked, in a server that had gone back before.
    #[test]
    fn a_server_that_kept_the_name_of_the_old_program_runs_the_new_one() -> Tested {
        use std::os::unix::process::CommandExt as _;
        use std::process::Stdio;
        let old = Path::new("/home/me/bin").join(BACKUP_DIR).join("phux");
        assert!(is_put_aside(&old, None));
        let mut server = std::process::Command::new("/bin/sh")
            .arg0(&old)
            .args(["-c", "echo; read -r line; echo"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // Its name is there a moment after its start, and by then it says something.
        let answer = server.stdout.as_mut().ok_or("no stdout")?;
        answer.read_exact(&mut [0])?;
        let pid = i32::try_from(server.id())?;
        let (called, runs) = (process_argv(pid), program_of(pid));
        server.kill()?;
        server.wait()?;
        assert_eq!(
            called.ok_or("no name")?.first(),
            old.to_str().map(String::from).as_ref()
        );
        assert!(!is_put_aside(&runs.ok_or("no program")?, None));
        Ok(())
    }

    #[test]
    fn the_reason_is_the_last_one_since_it_was_asked() -> Tested {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("server.log");
        let line = |why: &str| format!("phux: error: server: {CAN_NOT}{why}\n");
        std::fs::write(&path, line("long ago"))?;
        let log = Log::of(path.clone());
        assert_eq!(log.why(), None);
        let after = format!("{}{}more\n", line("long ago"), line("no edge"));
        std::fs::write(&path, after)?;
        assert_eq!(log.why().as_deref(), Some("no edge"));
        std::fs::write(&path, line("new"))?;
        assert_eq!(Log::of(dir.path().join("none")).why(), None);
        assert_eq!(log.why().as_deref(), Some("new"));
        assert!(told(None).ends_with("with the old one: its log says why"));
        std::fs::write(&path, "")?;
        assert_eq!(log.why(), None);
        Ok(())
    }
}
