//! What a guest can and can't do in a folder, and what is kept.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::Path;

use tempfile::TempDir;

use crate::changes::{Feed, Mine};
use crate::folder::Folder;
use crate::grep::grep;
use crate::trash::{self, Room};
use crate::words::{Base, Done, Edit, Grep, Kind, Move, Options, What};

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

impl std::error::Error for crate::folder::No {}

impl std::fmt::Display for crate::folder::No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a folder may be shared. A Mac's own temporary folder is in `/private`,
/// which never is; beside this program is a folder of whoever builds it.
pub(crate) fn place() -> Tested<TempDir> {
    if !cfg!(target_os = "macos") {
        return Ok(tempfile::tempdir()?);
    }
    let program = std::env::current_exe()?;
    Ok(tempfile::tempdir_in(program.parent().ok_or("no folder")?)?)
}

/// A home with a folder `notes` in it, and a secret beside that.
fn home() -> Tested<TempDir> {
    let home = place()?;
    fs::create_dir(home.path().join("notes"))?;
    fs::write(home.path().join("secret"), "secret")?;
    Ok(home)
}

fn notes(home: &TempDir) -> std::path::PathBuf {
    home.path().join("notes")
}

fn options(folder: &Path) -> Options {
    Options {
        folder: folder.to_string_lossy().into_owned(),
        ..Options::default()
    }
}

fn open(home: &TempDir) -> Tested<Folder> {
    let all = options(&notes(home));
    Ok(Folder::open(&all, Some(home.path()))?)
}

fn write(folder: &Folder, path: &str, base: &Base, bytes: &str) -> Tested<Done> {
    Ok(folder.write(&folder.path(path)?, base, bytes.as_bytes())?)
}

fn names(folder: &Folder, at: &str) -> Tested<Vec<String>> {
    let found = folder.list(at)?.entries.into_iter();
    Ok(found.map(|one| one.name).collect())
}

fn remove(folder: &Folder, path: &str, room: Room, now: u64) -> Tested {
    Ok(trash::put(folder, &folder.path(path)?, room, now)?)
}

/// Every way to name something that is not shared, for every verb there is.
#[test]
fn no_path_leaves_the_share() -> Tested {
    let home = home()?;
    let at = notes(&home);
    let folder = open(&home)?;
    write(&folder, "a.md", &Base::Any, "a")?;
    for hidden in [".git", ".phux-share", "node_modules", "sub"] {
        fs::create_dir_all(at.join(hidden))?;
        fs::write(at.join(hidden).join("x"), "secret")?;
    }
    fs::write(at.join(".env"), "secret")?;
    symlink("../secret", at.join("link"))?;
    symlink("..", at.join("up"))?;
    fs::hard_link(home.path().join("secret"), at.join("hard"))?;
    let closed = [
        "",
        "..",
        "../secret",
        "sub/../../secret",
        "/etc/passwd",
        "link",
        "up/secret",
        "hard",
        ".env",
        ".ENV",
        ".git/x",
        ".GIT/x",
        ".g\u{200c}it/x",
        ".phux-share/x",
        ".Phux-Share/x",
        "node_modules/x",
        "a\0",
        "sub",
    ];
    for path in closed {
        assert!(folder.read(path).is_err(), "read {path:?}");
        let written = folder
            .path(path)
            .and_then(|it| folder.write(&it, &Base::Any, b"mine"));
        assert!(written.is_err(), "write {path:?}");
        for (from, to) in [(path, "b.md"), ("a.md", path)] {
            let (from, to) = (from.to_owned(), to.to_owned());
            let base = Base::Any;
            let moved = folder.rename(&Move { from, to, base });
            assert!(moved.is_err(), "move {path:?}");
        }
        assert!(
            remove(&folder, path, Room::default(), 1).is_err(),
            "{path:?}"
        );
        let base = Base::Any;
        let (old, new) = ("secret".to_owned(), "mine".to_owned());
        let path = path.to_owned();
        assert!(
            folder
                .edit(&Edit {
                    path,
                    old,
                    new,
                    base
                })
                .is_err()
        );
    }
    for path in ["..", "up", ".git", ".phux-share", "node_modules"] {
        assert!(folder.list(path).is_err(), "list {path:?}");
    }
    assert_eq!(fs::read_to_string(home.path().join("secret"))?, "secret");
    assert_eq!(names(&folder, "")?, ["a.md", "hard", "link", "sub", "up"]);
    let links = folder.list("")?.entries.into_iter();
    let links = links.filter(|one| one.kind == Kind::Link).count();
    assert_eq!(links, 2);
    let ask = Grep {
        pattern: "secret".to_owned(),
        ..Grep::default()
    };
    let hits = grep(&folder, &ask)?.hits;
    let hits: Vec<_> = hits.into_iter().map(|hit| hit.path).collect();
    assert_eq!(hits, ["sub/x"]);
    Ok(())
}

#[test]
fn a_home_a_system_folder_and_a_repository_are_not_shared() -> Tested {
    let home = home()?;
    fs::create_dir_all(notes(&home).join(".git/hooks"))?;
    let git = notes(&home).join(".git/hooks");
    for path in [Path::new("/"), Path::new("/etc"), home.path(), &git] {
        let opened = Folder::open(&options(path), Some(home.path()));
        assert!(opened.is_err(), "{}", path.display());
    }
    Ok(())
}

#[test]
fn one_file_alone_is_all_there_is() -> Tested {
    let home = home()?;
    fs::write(notes(&home).join("plan.md"), "plan")?;
    fs::write(notes(&home).join("other.md"), "plan")?;
    let one = Options {
        only: Some("plan.md".to_owned()),
        ..options(&notes(&home))
    };
    let folder = Folder::open(&one, Some(home.path()))?;
    assert_eq!(names(&folder, "")?, ["plan.md"]);
    assert_eq!(folder.read("plan.md")?.1, b"plan");
    assert!(folder.read("other.md").is_err());
    assert!(write(&folder, "new.md", &Base::Any, "x").is_err());
    let feed = Feed::new(&folder, None, 1);
    assert_eq!(feed.files().len(), 1);
    let ask = Grep {
        pattern: "plan".to_owned(),
        ..Grep::default()
    };
    assert_eq!(grep(&folder, &ask)?.hits.len(), 1);
    Ok(())
}

/// Of two that began with the same file, the second is told so and loses
/// nothing.
#[test]
fn the_second_of_two_writers_is_told() -> Tested {
    let home = home()?;
    let folder = open(&home)?;
    let Done::Done(Some(first)) = write(&folder, "a/b.md", &Base::Absent, "one")? else {
        return Err("it was not written".into());
    };
    let base = Base::Is(first.version);
    assert!(matches!(
        write(&folder, "a/b.md", &base, "two")?,
        Done::Done(_)
    ));
    let late = write(&folder, "a/b.md", &base, "three")?;
    let there = folder.read("a/b.md")?;
    assert_eq!(late, Done::Changed(Some(there.0)));
    assert_eq!(there.1, b"two");
    assert!(matches!(
        write(&folder, "a/b.md", &Base::Absent, "four")?,
        Done::Changed(Some(_))
    ));
    let edit = |old: &str, base: Base| Edit {
        path: "a/b.md".to_owned(),
        old: old.to_owned(),
        new: "2".to_owned(),
        base,
    };
    assert!(matches!(folder.edit(&edit("two", base))?, Done::Changed(_)));
    assert!(folder.edit(&edit("not there", Base::Any)).is_err());
    assert!(matches!(
        folder.edit(&edit("two", Base::Any))?,
        Done::Done(_)
    ));
    assert_eq!(folder.read("a/b.md")?.1, b"2");
    Ok(())
}

#[test]
fn a_script_stays_one_and_a_name_that_is_taken_stays() -> Tested {
    let home = home()?;
    let folder = open(&home)?;
    let script = notes(&home).join("run.sh");
    fs::write(&script, "one")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    write(&folder, "run.sh", &Base::Any, "two")?;
    assert_eq!(fs::metadata(&script)?.mode() & 0o777, 0o755);
    write(&folder, "other", &Base::Any, "other")?;
    let to = |to: &str| Move {
        from: "run.sh".to_owned(),
        to: to.to_owned(),
        base: Base::Any,
    };
    assert!(folder.rename(&to("other")).is_err());
    assert_eq!(folder.read("other")?.1, b"other");
    folder.rename(&to("bin/run.sh"))?;
    assert_eq!(folder.read("bin/run.sh")?.1, b"two");
    Ok(())
}

#[test]
fn what_is_removed_comes_back() -> Tested {
    let home = home()?;
    let folder = open(&home)?;
    let room = Room::default();
    for (now, text) in [(1, "one"), (2, "two")] {
        write(&folder, "a/b.md", &Base::Absent, text)?;
        remove(&folder, "a/b.md", room, now)?;
    }
    let ignore = notes(&home).join(".phux-share/.gitignore");
    assert_eq!(fs::read_to_string(ignore)?, "*\n");
    let path = folder.path("a/b.md")?;
    trash::restore(&folder, &path, 3)?;
    assert_eq!(folder.read("a/b.md")?.1, b"two");
    // It never takes the place of a file.
    assert!(trash::restore(&folder, &path, 3).is_err());
    remove(&folder, "a/b.md", room, 4)?;
    let after_a_year = 365 * 24 * 3600 * 1000;
    assert!(trash::restore(&folder, &path, after_a_year).is_err());
    Ok(())
}

#[test]
fn a_full_trash_refuses_and_deletes_nothing() -> Tested {
    let home = home()?;
    let folder = open(&home)?;
    for name in ["a", "b", "c"] {
        write(&folder, name, &Base::Any, "1234")?;
    }
    let bytes = Room { bytes: 7, files: 9 };
    let files = Room {
        bytes: 99,
        files: 1,
    };
    remove(&folder, "a", bytes, 1)?;
    assert!(remove(&folder, "b", bytes, 2).is_err());
    assert!(remove(&folder, "b", files, 2).is_err());
    assert_eq!(names(&folder, "")?, ["b", "c"]);
    trash::restore(&folder, &folder.path("a")?, 3)?;
    assert_eq!(names(&folder, "")?, ["a", "b", "c"]);
    Ok(())
}

/// Also what another program does is there, and only the owner reads who.
#[test]
fn changes_tell_who_and_what() -> Tested {
    let home = home()?;
    let folder = open(&home)?;
    let mut feed = Feed::new(&folder, None, 1000);
    fs::write(notes(&home).join("theirs"), "1")?;
    assert!(feed.look(&folder, None, 1001));
    assert!(!feed.look(&folder, None, 1002));
    let Done::Done(version) = write(&folder, "mine", &Base::Any, "1")? else {
        return Err("it was not written".into());
    };
    let mine = Mine {
        paths: ["mine", "mine"],
        version,
        by: "ann",
    };
    feed.look(&folder, Some(&mine), 1003);
    fs::remove_file(notes(&home).join("theirs"))?;
    feed.look(&folder, None, 1004);
    let all = feed.since(1000, true);
    let what: Vec<_> = all
        .changes
        .iter()
        .map(|one| (&*one.path, one.what))
        .collect();
    let created = What::Created;
    assert_eq!(
        what,
        [
            ("theirs", created),
            ("mine", created),
            ("theirs", What::Removed)
        ]
    );
    assert!(!all.missed);
    let by = |changes: &[crate::words::Change]| changes[1].by.clone();
    assert_eq!(by(&all.changes).as_deref(), Some("ann"));
    assert_eq!(by(&feed.since(0, false).changes), None);
    // The next server goes on with the numbers.
    let next = Feed::new(&folder, Some(feed.said()), 5000);
    assert!(next.since(all.next, true).changes.is_empty());
    // One that lost them says so.
    let lost = Feed::new(&folder, None, 5000);
    assert!(lost.since(all.next, true).missed);
    Ok(())
}
