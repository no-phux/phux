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

    /// Have the next attach write this build's own client again: the file may
    /// be why it could not run.
    pub(super) fn forget(&self) {
        if let Self::Own(path) = self {
            let _ = std::fs::remove_file(path);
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
    if CARRIED.is_empty() || !std::io::stdin().is_terminal() {
        return None;
    }
    if !wanted(std::env::var(UI_ENV).ok().as_deref(), setting) {
        return None;
    }
    let directory = phux_config::instance::state_dir().join("blood-ui");
    // Signing changes it after the build, so the compiler must not know what is in it.
    let ready = match own::Carried::read(std::hint::black_box(CARRIED)) {
        Some(carried) => own::ready(&directory, &carried).await,
        None => Err("this build does not hold it whole".to_owned()),
    };
    match ready {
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
static CARRIED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/carried"));
#[cfg(not(blood_client))]
static CARRIED: &[u8] = &[];

mod own {
    use std::io::{self, Write as _};
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
    use std::path::{Path, PathBuf};
    use std::process::{ExitStatus, Stdio};
    use std::time::Duration;

    /// How long the client may take to say its version.
    const PATIENCE: Duration = Duration::from_secs(5);
    const NAME: &str = "bphux-";

    /// The client in this executable. Another build's has another `id`.
    pub(super) struct Carried {
        pub(super) id: u64,
        pub(super) bytes: &'static [u8],
    }

    impl Carried {
        /// What `crates/phux/build.rs` laid out, or tools/src/blood/carried.ts after it.
        pub(super) fn read(carried: &'static [u8]) -> Option<Self> {
            let (numbers, place) = carried.get(32..)?.split_at_checked(24)?;
            let mut numbers = numbers
                .as_chunks::<8>()
                .0
                .iter()
                .map(|number| u64::from_le_bytes(*number));
            let id = numbers.next()?;
            let bytes = place.get(..usize::try_from(numbers.next()?).ok()?)?;
            (!bytes.is_empty()).then_some(Self { id, bytes })
        }
    }

    /// Beside the client: what [`seen`] said of the file that was last found
    /// to be the carried one.
    const NOTE: &str = "seen";

    /// The client as a program in `directory`. Reading the file and trying it
    /// takes longer than the client takes to start, so it is read again only
    /// when anything about it differs from the note, and tried when written.
    pub(super) async fn ready(directory: &Path, client: &Carried) -> Result<PathBuf, String> {
        let path = directory.join(format!("{NAME}{:016x}", client.id));
        let now = seen(&path, client);
        if now.is_some() && now == std::fs::read_to_string(directory.join(NOTE)).ok() {
            return Ok(path);
        }
        // Looked at before it is read: a change meanwhile is another time.
        if now.is_some() && std::fs::read(&path).is_ok_and(|found| found == client.bytes) {
            note(directory, now);
            return Ok(path);
        }
        write(directory, &path, client.bytes)
            .map_err(|error| format!("writing {}: {error}", path.display()))?;
        if let Err(why) = starts(&path).await {
            let _ = std::fs::remove_file(&path);
            return Err(why);
        }
        note(directory, seen(&path, client));
        remove_others(directory, &path);
        Ok(path)
    }

    /// What tells of a change to the file, whose change time nobody can set.
    /// None unless it has the client's length and is this user's alone.
    fn seen(path: &Path, client: &Carried) -> Option<String> {
        let file = std::fs::symlink_metadata(path).ok()?;
        let me = rustix::process::geteuid().as_raw();
        let own = file.is_file() && file.uid() == me && file.mode() & 0o7777 == 0o700;
        (own && file.len() == client.bytes.len() as u64).then(|| {
            let (at, nanos) = (file.ctime(), file.ctime_nsec());
            format!("{} {me} {} {at}.{nanos:09}\n", client.id, file.ino())
        })
    }

    /// Without a note the file is only read again next time.
    fn note(directory: &Path, seen: Option<String>) {
        if let Some(seen) = seen {
            let _ = std::fs::write(directory.join(NOTE), seen);
        }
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
            .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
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
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

        use super::{Carried, ready};

        type Tested = Result<(), Box<dyn std::error::Error>>;
        const RUNS: Carried = Carried {
            id: 2,
            bytes: b"#!/bin/sh\nexit 0\n",
        };

        #[test]
        fn a_carried_client_ends_where_its_place_begins_to_be_empty() {
            let of = |length: u64| {
                let mut carried = vec![b'-'; 32];
                for number in [7, length, 5] {
                    carried.extend(number.to_le_bytes());
                }
                carried.extend(b"run\0\0");
                Carried::read(carried.leak()).map(|client| (client.id, client.bytes))
            };
            assert_eq!(of(3), Some((7, &b"run"[..])));
            assert_eq!(of(0), None);
            assert_eq!(of(6), None);
            assert_eq!(of(u64::MAX), None);
            assert!(Carried::read(&[0; 40]).is_none());
        }

        #[tokio::test]
        async fn a_client_is_written_once_and_replaces_an_earlier_one() -> Tested {
            let home = tempfile::tempdir()?;
            let directory = home.path().join("state/blood-ui");
            let earlier = ready(&directory, &Carried { id: 1, ..RUNS }).await?;
            let path = ready(&directory, &RUNS).await?;
            assert!(!earlier.exists());
            let made = std::fs::metadata(&path)?.modified()?;
            assert_eq!(ready(&directory, &RUNS).await?, path);
            assert_eq!(std::fs::metadata(&path)?.modified()?, made);
            Ok(())
        }

        #[tokio::test]
        async fn a_client_cut_short_or_forgotten_is_written_again() -> Tested {
            let home = tempfile::tempdir()?;
            let path = ready(home.path(), &RUNS).await?;
            // Cut short, and changed at the same length.
            for damaged in [&b"#!/bin/sh\n"[..], b"#!/bin/sh\nexit 1\n"] {
                std::fs::write(&path, damaged)?;
                assert_eq!(ready(home.path(), &RUNS).await?, path);
                assert_eq!(std::fs::read(&path)?, RUNS.bytes);
            }
            super::super::Client::Own(path.clone()).forget();
            assert!(!path.exists());
            assert_eq!(ready(home.path(), &RUNS).await?, path);
            assert_eq!(std::fs::read(&path)?, RUNS.bytes);
            Ok(())
        }

        #[tokio::test]
        async fn a_client_others_may_write_is_replaced() -> Tested {
            let home = tempfile::tempdir()?;
            let path = ready(home.path(), &RUNS).await?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o722))?;
            assert_eq!(ready(home.path(), &RUNS).await?, path);
            assert_eq!(std::fs::metadata(&path)?.mode() & 0o7777, 0o700);
            Ok(())
        }

        #[tokio::test]
        async fn a_client_that_cannot_start_says_why_and_is_not_kept() -> Tested {
            let home = tempfile::tempdir()?;
            let of = |bytes| Carried { id: 3, bytes };
            let failed = ready(home.path(), &of(b"#!/bin/sh\nexit 3\n")).await;
            assert_eq!(failed, Err("exited with status 3".to_owned()));
            assert!(!home.path().join("bphux-0000000000000003").exists());
            let missing = ready(home.path(), &of(b"#!/no/such/program\n")).await;
            assert!(missing.is_err_and(|why| why.starts_with("running ")));
            let file = home.path().join("file");
            std::fs::write(&file, "")?;
            let nowhere = ready(&file, &RUNS).await;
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
