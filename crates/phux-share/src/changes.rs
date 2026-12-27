//! What became of the files of a share: by phux, and by any other program.
//!
//! What others do is found by looking again, so of two changes in between only
//! the last one is seen.

use std::collections::{BTreeMap, VecDeque};
use std::os::fd::{AsFd as _, BorrowedFd};

use phux_beneath::{NodeKind, list, open_child, stat_name};
use serde::{Deserialize, Serialize};

use crate::folder::{FOLDER, Folder, MOST_LOOKED_AT};
use crate::grep::join;
use crate::words::{Change, News, Version, What};

/// The most that are kept.
const MOST_KEPT: usize = 1000;
/// The most that one answer has.
const MOST_AT_ONCE: usize = 200;
const DEEPEST: usize = 64;

/// By which another file is told from the same one, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) size: u64,
    changed: (i64, i64),
    inode: u64,
}

pub(crate) type Files = BTreeMap<String, Stamp>;

/// Every file that is shared, and whether these are all. Those of one with too
/// many are not followed.
pub(crate) fn look(folder: &Folder) -> (Files, bool) {
    let mut files = Files::new();
    let is_whole = add(folder, folder.root(), "", 0, &mut files);
    (files, is_whole)
}

fn add(folder: &Folder, dir: BorrowedFd<'_>, at: &str, deep: usize, files: &mut Files) -> bool {
    let found = dir
        .try_clone_to_owned()
        .and_then(|dir| list(dir, MOST_LOOKED_AT));
    let Ok((found, more)) = found else {
        return false;
    };
    let mut is_whole = !more;
    for one in found {
        if one.symlink || folder.is_left_out(&one.name) {
            continue;
        }
        let path = join(at, &one.name);
        if folder.only().is_some_and(|only| only != path) {
            continue;
        }
        if one.directory {
            let child = open_child(dir, &one.name, FOLDER);
            is_whole &= deep < DEEPEST
                && child.is_ok_and(|child| add(folder, child.as_fd(), &path, deep + 1, files));
        } else if files.len() >= MOST_LOOKED_AT {
            return false;
        } else if let Some(stamp) = stamp(dir, &one.name) {
            files.insert(path, stamp);
        }
    }
    is_whole
}

fn stamp(dir: BorrowedFd<'_>, name: &str) -> Option<Stamp> {
    let stat = stat_name(dir, name).ok()?;
    (stat.kind == NodeKind::File).then_some(Stamp {
        size: stat.size,
        changed: (stat.mtime, stat.mtime_nsec),
        inode: stat.ino,
    })
}

/// What there was, and what became of it.
#[derive(Debug, Default)]
pub(crate) struct Feed {
    files: Files,
    is_whole: bool,
    said: Said,
}

/// What goes on in the next server.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct Said {
    kept: VecDeque<Change>,
    /// The number of the last one.
    last: u64,
    /// That of the last one that is not kept any more.
    dropped: u64,
}

impl Feed {
    /// Numbers begin with the time, so those of the next server are higher.
    pub(crate) fn new(folder: &Folder, said: Option<Said>, now: u64) -> Self {
        let (files, is_whole) = look(folder);
        Self {
            files,
            is_whole,
            said: said.unwrap_or_else(|| Said {
                kept: VecDeque::new(),
                last: now,
                dropped: now,
            }),
        }
    }

    pub(crate) fn said(&self) -> Said {
        self.said.clone()
    }

    pub(crate) const fn files(&self) -> &Files {
        &self.files
    }

    /// The number of the last change.
    pub(crate) const fn last(&self) -> u64 {
        self.said.last
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.files.values().map(|one| one.size).sum()
    }

    /// Look again, and say what is not as it was. What `mine` names was changed
    /// by a call, with the file as it is after that.
    pub(crate) fn look(&mut self, folder: &Folder, mine: Option<&Mine<'_>>, now: u64) -> bool {
        let (files, is_whole) = look(folder);
        let last = self.said.last;
        let both = self.is_whole && is_whole;
        let was = std::mem::replace(&mut self.files, files);
        self.is_whole = is_whole;
        let gone = was.keys().filter(|path| !self.files.contains_key(*path));
        let mut news: Vec<_> = gone.map(|path| (path.clone(), What::Removed)).collect();
        for (path, stamp) in &self.files {
            match was.get(path) {
                None => news.push((path.clone(), What::Created)),
                Some(was) if was != stamp => news.push((path.clone(), What::Written)),
                Some(_) => {}
            }
        }
        // With some of the files alone, one that is new to us may not be new.
        news.retain(|(path, _)| both || mine.is_some_and(|mine| mine.is_about(path)));
        for (path, what) in news {
            let mine = mine.filter(|mine| mine.is_about(&path));
            self.say(path, what, mine, now);
        }
        self.said.last != last
    }

    fn say(&mut self, path: String, what: What, mine: Option<&Mine<'_>>, now: u64) {
        let said = &mut self.said;
        said.last = said.last.saturating_add(1);
        let now_is = mine.and_then(|mine| mine.version.clone());
        said.kept.push_back(Change {
            number: said.last,
            path,
            what,
            now: now_is.filter(|_| what != What::Removed),
            by: mine.map(|mine| mine.by.to_owned()),
            at: now,
        });
        while said.kept.len() > MOST_KEPT {
            let dropped = said.kept.pop_front();
            said.dropped = dropped.map_or(said.dropped, |one| one.number);
        }
    }

    /// Those after `after`. Only the owner reads who did them.
    pub(crate) fn since(&self, after: u64, is_owner: bool) -> News {
        let said = &self.said;
        // From another store, or from a clock that ran ahead.
        let is_ahead = after > said.last;
        let after = if is_ahead { 0 } else { after };
        let newer = said.kept.iter().filter(|one| one.number > after);
        let changes: Vec<_> = newer
            .take(MOST_AT_ONCE)
            .cloned()
            .map(|one| Change {
                by: one.by.filter(|_| is_owner),
                ..one
            })
            .collect();
        News {
            next: changes.last().map_or(said.last, |one| one.number),
            missed: is_ahead || (after != 0 && after < said.dropped),
            changes,
        }
    }
}

/// A change that a call made.
#[derive(Debug)]
pub(crate) struct Mine<'a> {
    pub(crate) paths: [&'a str; 2],
    pub(crate) version: Option<Version>,
    pub(crate) by: &'a str,
}

impl Mine<'_> {
    fn is_about(&self, path: &str) -> bool {
        self.paths.contains(&path)
    }
}
