//! Which terminal UI an attach uses. A build of the `blood` channel carries the
//! Blood client in its own executable, so that an update or a rollback replaces
//! both as one, and uses it unless the person chose the Rust UI.

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};

use super::CLIENT_ENV;

/// `rust` or `blood`: the terminal UI of this process, whatever the settings say.
pub(super) const UI_ENV: &str = "PHUX_UI";

/// The Blood client to attach with.
pub(in crate::commands::attach) enum Client {
    /// Named by [`CLIENT_ENV`]. It runs or the attach fails.
    Named(PathBuf),
    /// This build's own. The Rust UI takes over when it cannot run.
    Own(PathBuf),
}

impl Client {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Named(path) | Self::Own(path) => path,
        }
    }
}

/// The client to attach with, or none for the Rust UI. Says so when the client
/// this build carries should have been used and cannot run.
pub(in crate::commands::attach) async fn chosen() -> Option<Client> {
    let named = std::env::var_os(CLIENT_ENV).filter(|path| !path.is_empty());
    if let Some(path) = named {
        return Some(Client::Named(path.into()));
    }
    // Without a terminal there is nothing to choose, and the Rust UI says so.
    let bytes = CARRIED.filter(|_| std::io::stdin().is_terminal())?;
    if !wanted(std::env::var(UI_ENV).ok().as_deref(), setting) {
        return None;
    }
    let directory = phux_config::instance::state_dir().join("blood-ui");
    match own::ready(&directory, bytes).await {
        Ok(path) => Some(Client::Own(path)),
        Err(why) => {
            warn!("the Blood UI cannot start ({why}); using the Rust UI");
            None
        }
    }
}

/// `labs.blood-ui`. A config that cannot be read is reported elsewhere.
fn setting() -> bool {
    let id = phux_config::labs::BLOOD_UI;
    phux_config::loader::load().map_or(true, |config| config.labs.get(id).unwrap_or(true))
}

fn wanted(asked: Option<&str>, setting: impl FnOnce() -> bool) -> bool {
    match asked {
        Some("rust") => false,
        Some("blood") => true,
        None | Some("") => setting(),
        Some(other) => {
            warn!("{UI_ENV} is `rust` or `blood`, not `{other}`; ignoring it");
            setting()
        }
    }
}

#[cfg(blood_client)]
const CARRIED: Option<&[u8]> = Some(include_bytes!(env!("PHUX_BLOOD_CLIENT")));
#[cfg(not(blood_client))]
const CARRIED: Option<&[u8]> = None;

mod own {
    use std::io::{self, Write as _};
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    use std::path::{Path, PathBuf};
    use std::process::{ExitStatus, Stdio};
    use std::time::Duration;

    use sha2::{Digest as _, Sha256};

    /// How long the client may take to say its version.
    const PATIENCE: Duration = Duration::from_secs(5);
    const NAME: &str = "bphux-";

    /// The client as a program in `directory` that has been seen to start.
    pub(super) async fn ready(directory: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
        let digest = hex::encode(Sha256::digest(bytes));
        let path = directory.join(format!("{NAME}{}", &digest[..16]));
        // Compared whole: a file that was cut short or changed is written again.
        if std::fs::read(&path).is_ok_and(|found| found == bytes) {
            starts(&path).await?;
            return Ok(path);
        }
        write(directory, &path, bytes)
            .map_err(|error| format!("writing {}: {error}", path.display()))?;
        starts(&path).await?;
        remove_others(directory, &path);
        Ok(path)
    }

    fn write(directory: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        let new = directory.join(format!(".new-{}", uuid::Uuid::new_v4().simple()));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&new)
            .and_then(|mut file| file.write_all(bytes))
            .and_then(|()| std::fs::rename(&new, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        written
    }

    /// Runs the client for its version alone. A processor, a system or a mount
    /// that will not run it says so here, before the terminal is touched.
    async fn starts(path: &Path) -> Result<(), String> {
        match tokio::time::timeout(PATIENCE, version(path)).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(status)) => Err(super::super::ending_of(status)),
            Ok(Err(error)) => Err(format!("running {}: {error}", path.display())),
            Err(_) => Err("it did not answer".to_owned()),
        }
    }

    async fn version(path: &Path) -> io::Result<ExitStatus> {
        loop {
            let ran = tokio::process::Command::new(path)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status()
                .await;
            // A process forked while the file was written holds it until its exec.
            match ran {
                Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                ran => return ran,
            }
        }
    }

    /// Clients of earlier builds. One that still runs keeps its file open.
    fn remove_others(directory: &Path, path: &Path) {
        for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
            let other = entry.path();
            if other != path && entry.file_name().to_string_lossy().starts_with(NAME) {
                let _ = std::fs::remove_file(other);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::ready;

        type Tested = Result<(), Box<dyn std::error::Error>>;
        const RUNS: &[u8] = b"#!/bin/sh\nexit 0\n";

        #[tokio::test]
        async fn a_client_is_written_once_and_replaces_an_earlier_one() -> Tested {
            let home = tempfile::tempdir()?;
            let directory = home.path().join("state/blood-ui");
            let earlier = ready(&directory, b"#!/bin/sh\nexit 0 # 1\n").await?;
            let path = ready(&directory, RUNS).await?;
            assert!(!earlier.exists());
            let made = std::fs::metadata(&path)?.modified()?;
            assert_eq!(ready(&directory, RUNS).await?, path);
            assert_eq!(std::fs::metadata(&path)?.modified()?, made);
            std::fs::write(&path, b"#!/bin/sh\nexit 1\n")?;
            assert_eq!(ready(&directory, RUNS).await?, path);
            assert_eq!(std::fs::read(&path)?, RUNS);
            Ok(())
        }

        #[tokio::test]
        async fn a_client_that_cannot_start_says_why() -> Tested {
            let home = tempfile::tempdir()?;
            let failed = ready(home.path(), b"#!/bin/sh\nexit 3\n").await;
            assert_eq!(failed, Err("exited with status 3".to_owned()));
            let missing = ready(home.path(), b"#!/no/such/program\n").await;
            assert!(missing.is_err_and(|why| why.starts_with("running ")));
            let file = home.path().join("file");
            std::fs::write(&file, "")?;
            let nowhere = ready(&file, RUNS).await;
            assert!(nowhere.is_err_and(|why| why.starts_with("writing ")));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wanted;

    #[test]
    fn the_variable_goes_before_the_setting() {
        for (asked, setting, blood) in [
            (None, true, true),
            (None, false, false),
            (Some(""), false, false),
            (Some("rust"), true, false),
            (Some("blood"), false, true),
            (Some("go"), true, true),
        ] {
            assert_eq!(wanted(asked, || setting), blood, "{asked:?} {setting}");
        }
    }
}
