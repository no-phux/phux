//! Looking at what a 1.x phux keeps without leaving a trace of it.

use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::time::Duration;

use phux_core::ResourceKind;
use phux_work::{OperationId, SendMail};

use super::lifelike::desk;
use super::world::{World, running, terminal};
use super::*;
use crate::migrate::preview::take::{take, take_with};
use crate::migrate::preview::{Failure, Outcome, Places, Preview, Private, Server, UNCHECKED};
use crate::runtime::connections::socket::SocketLock;

const SOCKET: &str = "/tmp/preview test/phux.sock";

/// A file, what is in it, and its mode and every time it has.
type Trace = (PathBuf, Vec<u8>, [i64; 5]);

/// A state directory as a 1.x phux leaves it, and a place for copies.
struct Home {
    dir: tempfile::TempDir,
    places: Places,
}

impl Home {
    fn new() -> Checked<Self> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("tmp"))?;
        let places = Places::of(&dir.path().join("state"), Path::new(SOCKET));
        fs::create_dir_all(places.store.parent().ok_or("no folder")?)?;
        Ok(Self { dir, places })
    }

    fn temp(&self) -> PathBuf {
        self.dir.path().join("tmp")
    }

    fn look(&self) -> Result<Preview, Failure> {
        let private = Private::create(&self.temp()).map_err(|source| Failure::Io {
            doing: "making",
            path: self.temp(),
            source,
        })?;
        Preview::of(&self.places, &standing(), &private)
    }

    /// Everything a phux keeps, with its bytes and every time it has. Not the
    /// memory SQLite shares, which one process has only once, so here it is
    /// the server's: that it is left alone too is tested in phux-work.
    fn trace(&self) -> Checked<Vec<Trace>> {
        let mut found = Vec::new();
        let mut todo = vec![self.dir.path().join("state")];
        while let Some(path) = todo.pop() {
            if path.to_string_lossy().ends_with("-shm") {
                found.push((path, Vec::new(), [0; 5]));
                continue;
            }
            let m = fs::symlink_metadata(&path)?;
            let mut bytes = Vec::new();
            if m.is_dir() {
                for entry in fs::read_dir(&path)? {
                    todo.push(entry?.path());
                }
            } else {
                bytes = fs::read(&path)?;
            }
            let mode = i64::from(m.mode());
            let last = [mode, m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()];
            found.push((path, bytes, last));
        }
        found.sort();
        Ok(found)
    }

    fn has_no_copies(&self) -> Checked<bool> {
        Ok(fs::read_dir(self.temp())?.next().is_none())
    }
}

/// Two panes in two tabs.
fn plain() -> Checked<Org> {
    let mut world = World::new();
    world.names[2] = "notes";
    for number in [3, 4] {
        let row = world.add(ResourceKind::Terminal, 1, None);
        row.launch = Some(terminal(&["vim"], Some(number)));
        row.activation = Some(running(1));
    }
    world.tab(1, &[0]);
    world.tab(1, &[1]);
    world.org()
}

/// A server that has `org` and wrote it into the file beside its store only.
fn serve(home: &Home, org: &Org) -> Checked<(SqliteOrgStore, SocketLock)> {
    let lock = SocketLock::acquire(&home.places.store)?;
    let mut store = SqliteOrgStore::open(&home.places.store)?;
    store.import(org)?;
    store.commit(&phux_core::Transition::default(), 40, Stamp(1))?;
    assert!(fs::metadata(wal(home))?.len() > 0);
    Ok((store, lock))
}

fn wal(home: &Home) -> PathBuf {
    home.places.store.with_extension("sqlite3-wal")
}

/// A server that had `org` and lost power: the last of it is beside the store.
fn crashed(home: &Home, org: &Org) -> Checked {
    let other = Home::new()?;
    let server = serve(&other, org)?;
    for (from, to) in [
        (&other.places.store, &home.places.store),
        (&wal(&other), &wal(home)),
    ] {
        fs::copy(from, to)?;
    }
    drop(server);
    Ok(())
}

#[test]
fn a_running_server_is_looked_at_and_not_touched() -> Checked {
    let home = Home::new()?;
    let (mut store, _lock) = serve(&home, &plain()?)?;
    let before = home.trace()?;
    let seen = home.look()?;
    assert!(home.trace()? == before, "something was touched");
    assert!(home.has_no_copies()?);
    assert_eq!(
        (seen.server, seen.outcome),
        (Server::Running, Outcome::Clear)
    );
    // What is only in the file beside the store was seen too.
    assert_eq!(seen.report.after.blocks, 2);
    // It goes on as if nothing had been there.
    store.commit(&phux_core::Transition::default(), 41, Stamp(2))?;
    Ok(())
}

#[test]
fn migrate_check_never_writes_to_its_source() -> Checked {
    let home = Home::new()?;
    crashed(&home, &plain()?)?;
    // No lock, no index and no owner's mark: none of them is made.
    let before = home.trace()?;
    let seen = home.look()?;
    assert!(home.trace()? == before, "something was touched");
    assert!(home.has_no_copies()?);
    assert_eq!(seen.server, Server::Stopped);
    assert_eq!(seen.report.after.blocks, 2);

    // A folder nothing can be written to is as good.
    let folder = home.places.store.parent().ok_or("no folder")?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500))?;
    let seen = home.look();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    assert_eq!(seen?.report.after.blocks, 2);

    // A copy somebody made is only read too.
    let copies = home.dir.path().join("state/copies");
    let private = Private::create(&home.temp())?;
    let copy = take(&home.places.store, private.path(), "org")?.copy;
    fs::create_dir(&copies)?;
    fs::copy(copy, copies.join("mine"))?;
    let before = home.trace()?;
    let seen = Preview::of_copy(&copies.join("mine"), &standing())?;
    assert!(home.trace()? == before, "something was touched");
    assert_eq!((seen.server, seen.report.after.blocks), (Server::Copy, 2));
    let refused = Preview::of_copy(&home.places.store, &standing());
    assert!(matches!(
        refused,
        Err(Failure::Convert(super::super::Error::NotACopy))
    ));
    assert!(home.trace()? == before, "something was touched");
    Ok(())
}

/// The store is kept from a server while it is copied, for as long as one
/// waits at most.
#[test]
fn a_server_that_starts_meanwhile_starts() -> Checked {
    let home = Home::new()?;
    crashed(&home, &plain()?)?;
    let lock = phux_config::socket::server_lock_path(&home.places.store);
    File::create(&lock)?;
    let private = Private::create(&home.temp())?;
    let is_free = || File::open(&lock).is_ok_and(|file| file.try_lock().is_ok());
    let mut seen = Vec::new();
    for patience in [Duration::from_secs(60), Duration::ZERO] {
        take_with(
            &home.places.store,
            private.path(),
            "org",
            patience,
            &mut || {
                seen.push(is_free());
            },
        )?;
    }
    assert_eq!(seen, [false, true]);
    // It is let go afterwards, and two of these don't take each other for a
    // server.
    assert!(is_free());
    let other = File::open(&lock)?;
    other.try_lock_shared()?;
    assert!(!take(&home.places.store, private.path(), "org")?.in_use);

    // A server that got in is seen, once it is there.
    let mut server = None;
    drop(other);
    let taken = take_with(
        &home.places.store,
        private.path(),
        "org",
        Duration::ZERO,
        &mut || {
            server.get_or_insert_with(|| {
                let lock = SocketLock::acquire(&home.places.store).ok();
                let mut store = SqliteOrgStore::open(&home.places.store).ok();
                let wrote = store
                    .as_mut()
                    .map(|store| store.commit(&phux_core::Transition::default(), 41, Stamp(2)));
                (wrote.is_some_and(|wrote| wrote.is_ok()), store, lock)
            });
        },
    )?;
    assert!(server.is_some_and(|(wrote, _, lock)| wrote && lock.is_some()));
    assert!(taken.in_use);
    Ok(())
}

#[test]
fn a_store_that_never_rests_is_refused() -> Checked {
    let home = Home::new()?;
    crashed(&home, &plain()?)?;
    let private = Private::create(&home.temp())?;
    let mut times = 0;
    let refused = take_with(
        &home.places.store,
        private.path(),
        "org",
        Duration::ZERO,
        &mut || {
            times += 1;
            let _ = fs::write(wal(&home), format!("{times}"));
        },
    );
    assert!(matches!(refused, Err(Failure::Changing)), "{refused:?}");
    assert_eq!(times, 8);
    Ok(())
}

#[test]
fn the_copies_are_private_and_what_a_kill_left_goes() -> Checked {
    let home = Home::new()?;
    crashed(&home, &plain()?)?;
    let temp = home.temp();
    let used = Private::create(&temp)?;
    let taken = take(&home.places.store, used.path(), "org")?;
    let mode = |path: &Path| fs::metadata(path).map(|m| m.mode() & 0o777);
    assert_eq!(mode(used.path())?, 0o700);
    assert_eq!(mode(&taken.copy)?, 0o600);
    let files = used.path().join("files");
    for entry in fs::read_dir(files)? {
        assert_eq!(mode(&entry?.path())?, 0o600);
    }

    // As a killed run leaves it: nobody has it locked.
    let left = temp.join(format!("phux-preview-{}", "x".repeat(24)));
    fs::create_dir(&left)?;
    fs::write(left.join("secret"), "s")?;
    // Things of others with a name like it.
    let aim = home.dir.path().join("aim");
    fs::create_dir(&aim)?;
    let link = temp.join(format!("phux-preview-{}", "y".repeat(24)));
    symlink(&aim, &link)?;
    let short = temp.join("phux-preview-notes");
    fs::create_dir(&short)?;

    let next = Private::create(&temp)?;
    assert!(!left.exists());
    assert!(used.path().exists() && next.path().exists());
    assert!(aim.exists() && short.exists() && link.is_symlink());
    let paths = [used.path().to_owned(), next.path().to_owned()];
    drop((used, next));
    assert!(paths.iter().all(|path| !path.exists()));
    Ok(())
}

#[test]
fn what_cannot_be_said_is_refused_with_its_reason() -> Checked {
    let home = Home::new()?;
    let refused = home.look();
    assert!(matches!(refused, Err(Failure::NoStore(_))), "{refused:?}");
    fs::write(
        &home.places.store,
        "this is no database, and longer than a header".repeat(9),
    )?;
    let refused = home.look();
    assert!(matches!(refused, Err(Failure::Damaged(_))), "{refused:?}");
    assert!(home.has_no_copies()?);

    let full = phux_work::snapshot::SnapshotError::NoSpace {
        dir: "/tmp".into(),
        needed: 219_100_000,
        available: 90_000_000,
    };
    assert_eq!(
        Failure::from(full).to_string(),
        "a private copy needs 220 MB free in \"/tmp\", and 90 MB are"
    );
    Ok(())
}

#[test]
fn a_store_larger_than_the_disk_is_refused_before_it_is_copied() -> Checked {
    let home = Home::new()?;
    // Simulate a small disk, not a huge store: even a broken check is harmless.
    fs::write(&home.places.store, b"data")?;
    let private = Private::create(&home.temp())?;
    let available = 1024 * 1024 + 7;
    let refused = crate::migrate::preview::take::files(
        &home.places.store,
        private.path(),
        None,
        &mut || (),
        available,
    );
    assert!(
        matches!(refused, Err(Failure::NoSpace { needed, .. }) if needed == available + 1),
        "{refused:?}"
    );
    assert!(!private.path().join("files").exists());
    Ok(())
}

#[test]
fn a_missing_destination_fails_the_space_check() -> Checked {
    let home = Home::new()?;
    fs::write(&home.places.store, b"data")?;
    let result = take(&home.places.store, &home.temp().join("missing"), "org");
    assert!(
        matches!(
            result,
            Err(Failure::Io {
                doing: "checking free space in",
                ..
            })
        ),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn what_else_there_is_is_counted() -> Checked {
    let home = Home::new()?;
    crashed(&home, &plain()?)?;
    assert_eq!(home.look()?.rest, []);

    let mut work = phux_work::Store::open(&home.places.work)?;
    for body in ["one", "two"] {
        work.send_mail(&SendMail {
            operation_id: OperationId::generate()?,
            from: "@1".to_owned(),
            to: vec!["@2".to_owned()],
            thread: "plans".to_owned(),
            body: body.to_owned(),
        })?;
    }
    crate::auth::mint_token(&home.places.tokens)?;
    let scrollback = home.places.store.with_extension("scrollback");
    fs::create_dir(&scrollback)?;
    fs::write(scrollback.join("a"), "text")?;
    fs::write(&home.places.autosave, "{}")?;

    let before = home.trace()?;
    let seen = home.look()?;
    assert!(home.trace()? == before, "something was touched");
    drop(work);
    let found: Vec<_> = seen.rest.iter().map(|item| &item.found[..]).collect();
    let [work, devices, scrollback, autosave] = found[..] else {
        return Err(format!("{found:?}").into());
    };
    assert_eq!(work, "2 messages nobody has read");
    assert_eq!(devices, "1 paired device");
    assert_eq!(scrollback, "saved scrollback of 1 pane, less than 1 MB");
    assert!(autosave.starts_with("the autosave file of "));
    assert!(seen.rest.iter().all(|item| item.fate == UNCHECKED));
    assert_eq!(seen.outcome, Outcome::Clear);

    // One that can't be read is something to look at, never left out.
    fs::write(&home.places.tokens, "{\u{1b}")?;
    let seen = home.look()?;
    assert_eq!(seen.outcome, Outcome::Look);
    let text = seen.to_string();
    assert!(text.contains("- paired devices and keys: could not be read"));
    assert!(!text.contains('\u{1b}'));
    Ok(())
}

/// The texts are in files: read them when they change.
#[test]
fn the_page_is_what_a_person_can_act_on() -> Checked {
    for (name, org, server) in [
        ("preview-clear.txt", plain()?, true),
        ("preview-look.txt", desk()?.org, false),
    ] {
        let home = Home::new()?;
        let running = if server {
            Some(serve(&home, &org)?)
        } else {
            crashed(&home, &org)?;
            None
        };
        crate::auth::mint_token(&home.places.tokens)?;
        let seen = home.look()?;
        drop(running);
        let folder = home.places.store.parent().ok_or("no folder")?;
        let folder = folder.display().to_string();
        let text = seen.to_string();
        assert!(text.contains(&folder) && !text.contains("hunter2"));
        let text = text.replace(&folder, "/Users/you/.local/state/phux/org");
        let file = crate::org_store::v1::tests::crate_path("src/migrate/tests").join(name);
        let want = fs::read_to_string(&file).unwrap_or_default();
        assert!(text == want, "it reads otherwise than {name}:\n{text}");
    }
    Ok(())
}
