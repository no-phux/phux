//! Looking for text in all files of a share.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::os::fd::{AsFd as _, BorrowedFd};

use phux_beneath::{NodeKind, list, open_child, open_parent, stat_fd, stat_name};
use regex::Regex;

use crate::folder::{FILE, FOLDER, Folder, MOST_LOOKED_AT, No, Result};
use crate::words::{Grep, Hit, Hits, MOST_BYTES};

const MOST_HITS: usize = 10_000;
const MOST_TEXT: usize = 1024 * 1024;
const MOST_CONTEXT: u32 = 32;
const LONGEST_PATTERN: usize = 4096;
const DEEPEST: usize = 64;

/// A hit that waits for the lines after it.
struct Open {
    hit: Hit,
    wants: usize,
}

struct Search<'a> {
    folder: &'a Folder,
    pattern: Regex,
    context: usize,
    text: usize,
    found: Hits,
}

pub(crate) fn grep(folder: &Folder, ask: &Grep) -> Result<Hits> {
    if ask.pattern.is_empty() || ask.pattern.len() > LONGEST_PATTERN {
        return Err(No::new("a pattern has 1 to 4096 bytes"));
    }
    let pattern = if ask.fixed {
        regex::escape(&ask.pattern)
    } else {
        ask.pattern.clone()
    };
    let pattern = Regex::new(&pattern).map_err(|why| No::new(why.to_string()))?;
    let mut search = Search {
        folder,
        pattern,
        context: usize::try_from(ask.context.min(MOST_CONTEXT)).unwrap_or(0),
        text: 0,
        found: Hits::default(),
    };
    let path = folder.only().unwrap_or(&ask.path);
    if path.is_empty() {
        search.folder(folder.root(), "", 0);
        return Ok(search.found);
    }
    let checked = folder.path(path)?;
    let (dir, name) = open_parent(folder.root(), checked.as_rel())?;
    match stat_name(dir.as_fd(), &name)?.kind {
        NodeKind::File => search.file(dir.as_fd(), &name, path),
        _ => search.folder(folder.folder(path)?.as_fd(), path, 0),
    }
    Ok(search.found)
}

impl Search<'_> {
    fn folder(&mut self, dir: BorrowedFd<'_>, at: &str, deep: usize) {
        let found = dir
            .try_clone_to_owned()
            .and_then(|dir| list(dir, MOST_LOOKED_AT));
        let Ok((mut found, more)) = found else {
            return;
        };
        self.found.more |= more || deep > DEEPEST;
        if deep > DEEPEST {
            return;
        }
        found.sort_by(|one, other| one.name.cmp(&other.name));
        for one in found {
            if self.is_full() {
                return;
            }
            if one.symlink || self.folder.is_left_out(&one.name) {
                continue;
            }
            let path = join(at, &one.name);
            if !one.directory {
                self.file(dir, &one.name, &path);
            } else if let Ok(child) = open_child(dir, &one.name, FOLDER) {
                self.folder(child.as_fd(), &path, deep + 1);
            }
        }
    }

    const fn is_full(&self) -> bool {
        self.found.hits.len() >= MOST_HITS || self.text >= MOST_TEXT
    }

    /// What is no text, is too large, or has another name is left out, as it is
    /// from reading.
    fn file(&mut self, dir: BorrowedFd<'_>, name: &str, path: &str) {
        let Ok(file) = open_child(dir, name, FILE).map(File::from) else {
            return;
        };
        let is_read = stat_fd(file.as_fd())
            .is_ok_and(|it| it.kind == NodeKind::File && it.nlink == 1 && it.size <= MOST_BYTES);
        if is_read {
            // One that can't be read to its end is no text.
            let _ = self.lines(file, path);
        }
    }

    fn lines(&mut self, file: File, path: &str) -> io::Result<()> {
        let mut before: VecDeque<String> = VecDeque::new();
        let mut open: VecDeque<Open> = VecDeque::new();
        let lines = BufReader::new(file.take(MOST_BYTES)).lines();
        for (line, number) in lines.zip(1_u64..) {
            let line = line?;
            if line.contains('\0') {
                break;
            }
            for one in &mut open {
                one.hit.text = format!("{}\n{line}", one.hit.text);
                one.wants -= 1;
            }
            while let Some(done) = open.pop_front_if(|one| one.wants == 0) {
                self.keep(done.hit);
            }
            if self.is_full() {
                self.found.more = true;
                return Ok(());
            }
            if self.pattern.is_match(&line) {
                let text = before.iter().map(String::as_str).chain([&*line]);
                let hit = Hit {
                    path: path.to_owned(),
                    line: number,
                    text: text.collect::<Vec<_>>().join("\n"),
                };
                if self.context == 0 {
                    self.keep(hit);
                } else {
                    let wants = self.context;
                    open.push_back(Open { hit, wants });
                }
            }
            before.push_back(line);
            if before.len() > self.context {
                before.pop_front();
            }
        }
        for one in open {
            self.keep(one.hit);
        }
        Ok(())
    }

    fn keep(&mut self, hit: Hit) {
        if self.is_full() {
            self.found.more = true;
            return;
        }
        self.text += hit.path.len() + hit.text.len();
        self.found.hits.push(hit);
    }
}

pub(crate) fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}/{name}")
    }
}
