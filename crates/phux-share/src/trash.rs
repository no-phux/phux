//! What was removed, in `.phux-share/trash/TIME/PATH` of the folder.
//!
//! It stays there for [`KEPT`]. While the trash has no room, nothing more is
//! removed: what is in it is never deleted to make some.

use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::time::Duration;

use phux_beneath::{
    Found, NodeKind, ensure_parent, list_share, open_child, open_parent, private_dir, remove_dir,
    rename_new_at, stat_name, unlink_name, write_file,
};
use phux_protocol::share::path::{SharePath, relative};

use crate::folder::{FOLDER, Folder, MOST_LOOKED_AT, No, Result};

const HERE: &str = ".phux-share";
const TRASH: &str = "trash";
/// How long a file stays.
const KEPT: Duration = Duration::from_hours(7 * 24);
/// How deep it is looked through, which is as deep as a path can be.
const DEEPEST: usize = 2048;

/// How much there may be.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Room {
    pub(crate) bytes: u64,
    pub(crate) files: usize,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            bytes: 1024 * 1024 * 1024,
            files: 10_000,
        }
    }
}

/// Files and their bytes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Used {
    bytes: u64,
    files: usize,
}

/// Its folder. It is only the owner's to read, and git leaves it out.
fn open(folder: &Folder) -> Result<OwnedFd> {
    let here = private_dir(folder.root(), HERE)?;
    let ignore = relative(".gitignore").map_err(|why| No::new(why.to_string()))?;
    if stat_name(here.as_fd(), ".gitignore").is_err() {
        write_file(here.as_fd(), &ignore, b"*\n", true)?;
    }
    Ok(private_dir(here.as_fd(), TRASH)?)
}

fn names(dir: BorrowedFd<'_>) -> Vec<Found> {
    let dir = dir.try_clone_to_owned();
    let found = dir.and_then(|dir| list_share(dir, MOST_LOOKED_AT));
    found.map_or_default(|(found, _)| found)
}

/// When what is in the folder `name` was removed, in milliseconds.
fn removed_at(name: &str) -> Option<u64> {
    name.split('-').next()?.parse().ok()
}

fn count(dir: BorrowedFd<'_>, deep: usize, used: &mut Used) {
    for one in names(dir) {
        if !one.directory {
            used.files += 1;
            used.bytes = used.bytes.saturating_add(one.size);
        } else if deep < DEEPEST
            && let Ok(child) = open_child(dir, &one.name, FOLDER)
        {
            count(child.as_fd(), deep + 1, used);
        }
    }
}

fn delete(dir: BorrowedFd<'_>, name: &str, deep: usize) {
    if let Ok(child) = open_child(dir, name, FOLDER) {
        for one in names(child.as_fd()) {
            if !one.directory {
                let _ = unlink_name(child.as_fd(), &one.name);
            } else if deep < DEEPEST {
                delete(child.as_fd(), &one.name, deep + 1);
            }
        }
    }
    // One with something in it that was not deleted stays.
    let _ = remove_dir(dir, name);
}

/// Delete what has been there for longer than [`KEPT`].
fn sweep(trash: BorrowedFd<'_>, now: u64) {
    let kept = u64::try_from(KEPT.as_millis()).unwrap_or(u64::MAX);
    for one in names(trash) {
        let is_old = removed_at(&one.name).is_some_and(|at| at.saturating_add(kept) < now);
        if one.directory && is_old {
            delete(trash, &one.name, 0);
        }
    }
}

/// Take the file out of the folder.
pub(crate) fn put(folder: &Folder, path: &SharePath, room: Room, now: u64) -> Result<()> {
    let (from, name) = folder.file(path)?;
    let size = stat_name(from.as_fd(), &name)?.size;
    let trash = open(folder)?;
    sweep(trash.as_fd(), now);
    let mut used = Used::default();
    count(trash.as_fd(), 0, &mut used);
    if used.files >= room.files || used.bytes.saturating_add(size) > room.bytes {
        return Err(No::new(format!(
            "nothing was removed, for the trash is full. The owner of the folder can empty \
             {HERE}/{TRASH} in it. What is there goes by itself after {} days",
            KEPT.as_secs() / 86_400
        )));
    }
    let is_free = |name: &String| stat_name(trash.as_fd(), name).is_err();
    let mut free = (0_u32..).map(|n| format!("{now}-{n}")).filter(is_free);
    let place = free.next().ok_or_else(|| No::new("the trash is full"))?;
    let place = private_dir(trash.as_fd(), &place)?;
    let (to, to_name) = ensure_parent(place.as_fd(), path.as_rel())?;
    Ok(rename_new_at(
        from.as_fd(),
        &name,
        to.as_fd(),
        &to_name,
        path.as_str(),
    )?)
}

/// Put back the one that was removed last.
pub(crate) fn restore(folder: &Folder, path: &SharePath, now: u64) -> Result<()> {
    let trash = open(folder)?;
    sweep(trash.as_fd(), now);
    let mut places: Vec<_> = names(trash.as_fd())
        .into_iter()
        .filter_map(|one| {
            let (at, n) = one.name.split_once('-')?;
            Some((at.parse::<u64>().ok()?, n.parse::<u32>().ok()?, one.name))
        })
        .collect();
    places.sort_unstable();
    for (_, _, place) in places.into_iter().rev() {
        let Ok(place) = open_child(trash.as_fd(), &place, FOLDER) else {
            continue;
        };
        let Ok((from, name)) = open_parent(place.as_fd(), path.as_rel()) else {
            continue;
        };
        let is_it = stat_name(from.as_fd(), &name).is_ok_and(|it| it.kind == NodeKind::File);
        if !is_it {
            continue;
        }
        let (to, to_name) = ensure_parent(folder.root(), path.as_rel())?;
        let back = rename_new_at(from.as_fd(), &name, to.as_fd(), &to_name, path.as_str());
        return Ok(back?);
    }
    Err(No::new(format!("{} is not in the trash", path.as_str())))
}
