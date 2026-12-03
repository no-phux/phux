//! Recursive search from each directory descriptor.
//!
//! The walk does not return to the share root for each file, and it does
//! not follow a symlink.

use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};

use phux_beneath::{NodeKind, list, open_child, open_parent, read_at, stat_fd, stat_name};
use phux_protocol::share::path::SharePath;
use phux_protocol::share::{
    GrepHit, MAX_GREP_CONTEXT, MAX_GREP_MATCHES, MAX_GREP_OUTPUT, MAX_SHARE_FILE, MAX_SHARE_LIST,
    ShareAnswer, ShareCode,
};
use regex::Regex;

use super::db;
use super::store::{dir_flags, map_walk, share_path};

const FILE_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
const MAX_LINE: usize = 1024 * 1024;

pub(super) struct Query<'a> {
    pub(super) prefix: &'a str,
    pub(super) pattern: &'a str,
    pub(super) fixed: bool,
    pub(super) context: u32,
    pub(super) max_matches: u32,
    pub(super) all: bool,
    pub(super) excludes: &'a [String],
}

pub(super) fn search(root: &OwnedFd, query: &Query<'_>) -> ShareAnswer {
    if !query.prefix.is_empty() && share_path(query.prefix).is_err() {
        return db::error(ShareCode::InvalidPath);
    }
    if prefix_excluded(query.prefix, query.excludes) {
        return ShareAnswer::Grep {
            matches: Vec::new(),
            truncated: false,
        };
    }
    let Ok(re) = compile(query.pattern, query.fixed) else {
        return db::error(ShareCode::InvalidPattern);
    };
    let mut run = Run {
        re,
        context: usize::try_from(query.context.min(MAX_GREP_CONTEXT)).unwrap_or(0),
        max_matches: match_cap(query.max_matches),
        all: query.all,
        excludes: query.excludes.to_vec(),
        matches: Vec::new(),
        bytes: 0,
        truncated: false,
    };
    if let Err(code) = run.start(root, query.prefix) {
        return db::error(code);
    }
    ShareAnswer::Grep {
        matches: run.matches,
        truncated: run.truncated,
    }
}

fn match_cap(max_matches: u32) -> usize {
    if max_matches == 0 {
        MAX_GREP_MATCHES
    } else {
        usize::try_from(max_matches)
            .unwrap_or(MAX_GREP_MATCHES)
            .min(MAX_GREP_MATCHES)
    }
}

fn compile(pattern: &str, fixed: bool) -> Result<Regex, ()> {
    if pattern.is_empty() || pattern.len() > 4096 {
        return Err(());
    }
    let pattern = if fixed {
        regex::escape(pattern)
    } else {
        pattern.to_owned()
    };
    Regex::new(&pattern).map_err(|_| ())
}

fn prefix_excluded(prefix: &str, excludes: &[String]) -> bool {
    !prefix.is_empty() && prefix.split('/').any(|name| skipped(name, excludes))
}

/// A component the walk does not open: a store name, or one configured exclude.
fn skipped(name: &str, excludes: &[String]) -> bool {
    if phux_protocol::share::path::is_dotgit(name) || SharePath::parse(name).is_err() {
        return true;
    }
    phux_protocol::share::path::is_excluded_name(name, excludes)
}

struct Run {
    re: Regex,
    context: usize,
    max_matches: usize,
    all: bool,
    excludes: Vec<String>,
    matches: Vec<GrepHit>,
    bytes: usize,
    truncated: bool,
}

struct Pending {
    line: u64,
    parts: Vec<String>,
    after_left: usize,
}

impl Run {
    fn start(&mut self, root: &OwnedFd, prefix: &str) -> Result<(), ShareCode> {
        if prefix.is_empty() {
            let root = root.try_clone().map_err(|_| ShareCode::Forbidden)?;
            self.walk(&root, "", 0);
            return Ok(());
        }
        let path = share_path(prefix)?;
        let (parent, name) =
            open_parent(root.as_fd(), path.as_rel()).map_err(|error| map_walk(error.kind()))?;
        let stat = stat_name(parent.as_fd(), &name).map_err(|error| map_walk(error.kind()))?;
        match stat.kind {
            NodeKind::Directory => {
                let dir = open_child(parent.as_fd(), &name, dir_flags())
                    .map_err(|error| map_walk(error.kind()))?;
                self.walk(&dir, prefix, 0);
            }
            NodeKind::File => self.file(parent.as_fd(), &name, prefix),
            NodeKind::Symlink | NodeKind::Other => return Err(ShareCode::Forbidden),
        }
        Ok(())
    }

    fn walk(&mut self, dir: &OwnedFd, prefix: &str, depth: u32) {
        if self.truncated || depth > 64 {
            return;
        }
        let Ok(cloned) = dir.try_clone() else {
            return;
        };
        let Ok((entries, more)) = list(cloned, MAX_SHARE_LIST) else {
            return;
        };
        if more {
            self.truncated = true;
        }
        for entry in entries {
            if self.truncated {
                return;
            }
            if skipped(&entry.name, &self.excludes) || entry.symlink {
                continue;
            }
            let path = if prefix.is_empty() {
                entry.name.clone()
            } else {
                format!("{prefix}/{}", entry.name)
            };
            if entry.directory {
                if let Ok(child) = open_child(dir.as_fd(), &entry.name, dir_flags()) {
                    self.walk(&child, &path, depth.saturating_add(1));
                }
            } else {
                self.file(dir.as_fd(), &entry.name, &path);
            }
        }
    }

    fn file(&mut self, dir: std::os::fd::BorrowedFd<'_>, name: &str, path: &str) {
        if self.truncated {
            return;
        }
        let Ok(fd) = open_child(dir, name, FILE_FLAGS) else {
            return;
        };
        let file = File::from(fd);
        let Ok(stat) = stat_fd(file.as_fd()) else {
            return;
        };
        if stat.kind != NodeKind::File {
            return;
        }
        if stat.size > MAX_SHARE_FILE && !self.all {
            return;
        }
        self.scan(&file, stat.size, path);
    }

    fn scan(&mut self, file: &File, size: u64, path: &str) {
        let mut offset = 0_u64;
        let mut carry = Vec::new();
        let mut line_no = 1_u64;
        let mut prev = VecDeque::new();
        let mut pending = VecDeque::new();
        let mut skipping = false;
        while offset < size && !self.truncated {
            let mut buf = [0_u8; 8192];
            let Ok(n) = read_at(file.as_fd(), offset, &mut buf) else {
                return;
            };
            if n == 0 {
                break;
            }
            if buf[..n].contains(&0) {
                return;
            }
            offset += u64::try_from(n).unwrap_or(0);
            carry.extend_from_slice(&buf[..n]);
            if !self.drain_lines(
                path,
                &mut carry,
                &mut line_no,
                &mut prev,
                &mut pending,
                &mut skipping,
            ) {
                return;
            }
        }
        if !skipping
            && !carry.is_empty()
            && !self.truncated
            && carry.len() <= MAX_LINE
            && let Ok(text) = String::from_utf8(carry)
        {
            self.consume(path, line_no, text, &mut prev, &mut pending);
        }
        self.flush(path, &mut pending);
    }

    fn drain_lines(
        &mut self,
        path: &str,
        carry: &mut Vec<u8>,
        line_no: &mut u64,
        prev: &mut VecDeque<String>,
        pending: &mut VecDeque<Pending>,
        skipping: &mut bool,
    ) -> bool {
        while let Some(nl) = carry.iter().position(|byte| *byte == b'\n') {
            if self.truncated {
                return false;
            }
            let mut line: Vec<u8> = carry.drain(..=nl).collect();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let skip = *skipping || line.len() > MAX_LINE;
            *skipping = false;
            *line_no = line_no.saturating_add(1);
            if skip {
                continue;
            }
            let Ok(text) = String::from_utf8(line) else {
                return false;
            };
            self.consume(path, line_no.saturating_sub(1), text, prev, pending);
        }
        if carry.len() > MAX_LINE {
            *skipping = true;
            carry.clear();
        }
        true
    }

    fn consume(
        &mut self,
        path: &str,
        line_no: u64,
        text: String,
        prev: &mut VecDeque<String>,
        pending: &mut VecDeque<Pending>,
    ) {
        for hit in pending.iter_mut() {
            if hit.after_left > 0 {
                hit.parts.push(text.clone());
                hit.after_left -= 1;
            }
        }
        self.flush_ready(path, pending);
        if !self.truncated && self.re.is_match(&text) {
            let mut parts: Vec<String> = prev.iter().cloned().collect();
            parts.push(text.clone());
            pending.push_back(Pending {
                line: line_no,
                parts,
                after_left: self.context,
            });
        }
        if self.context > 0 {
            prev.push_back(text);
            while prev.len() > self.context {
                prev.pop_front();
            }
        }
    }

    fn flush_ready(&mut self, path: &str, pending: &mut VecDeque<Pending>) {
        while pending.front().is_some_and(|hit| hit.after_left == 0) {
            let Some(hit) = pending.pop_front() else {
                break;
            };
            self.push(path, hit.line, hit.parts.join("\n"));
        }
    }

    fn flush(&mut self, path: &str, pending: &mut VecDeque<Pending>) {
        while let Some(hit) = pending.pop_front() {
            self.push(path, hit.line, hit.parts.join("\n"));
        }
    }

    fn push(&mut self, path: &str, line: u64, text: String) {
        let extra = path.len().saturating_add(text.len());
        if self.matches.len() >= self.max_matches
            || self.bytes.saturating_add(extra) > MAX_GREP_OUTPUT
        {
            self.truncated = true;
            return;
        }
        self.bytes = self.bytes.saturating_add(extra);
        self.matches.push(GrepHit {
            path: path.to_owned(),
            line,
            text,
        });
    }
}
