//! The file of one chat: a JSON object in each line, only ever added to.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use jiff::{SignedDuration, Timestamp};
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::search::TextBlock;
use phux_protocol::v2::host::TextAsked;
use phux_resource::creator::{REMEMBER_MS, Rows};
use serde::{Deserialize, Serialize};

use crate::{After, Line, Member, NOT_KNOWING, Page, What};

/// How many lines a client is shown, and how many are read at once.
const SHOWS: usize = 200;
/// Most bytes of them.
const SHOWS_BYTES: usize = 1024 * 1024;
/// About so many bytes are read at once for a search.
const READS_BYTES: u64 = 64 * 1024;
/// Most bytes of one chat. Whoever is invited may write, and the disk is the
/// owner's.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

/// A line as it is kept.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    line: Line,
    /// The request it came with, which adds it only once.
    operation: OperationId,
    /// The block that asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<BlockKey>,
    /// Whether an agent was added by who may type to it. It was not asked
    /// before this was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_checked: bool,
}

/// Who asks for a line, and by which request.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    pub(crate) by: String,
    pub(crate) from: Option<BlockKey>,
    pub(crate) operation: OperationId,
}

/// Something said, for the agents that were in the chat then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToPost {
    pub(crate) line: Line,
    pub(crate) operation: OperationId,
    pub(crate) to: Vec<Member>,
}

/// See the [module](self).
#[derive(Debug)]
pub(crate) struct Log {
    file: File,
    /// Where each line begins.
    begins: Vec<u64>,
    /// How many rows were said up to the end of each line ([`said`]).
    rows: Vec<u32>,
    ends: u64,
    newest: VecDeque<Line>,
    members: Vec<Member>,
    /// Those that get nothing: whoever added them may have had no right to.
    unknown: Vec<Member>,
    /// The requests that may be repeated, and when each came.
    done: HashMap<OperationId, Timestamp>,
}

impl Log {
    /// The path of `block`'s file in `dir`.
    pub(crate) fn path(dir: &Path, block: BlockKey) -> PathBuf {
        dir.join(format!("{block}.jsonl"))
    }

    /// The chat of `block`. One that goes on with what another block had gets a
    /// copy: each block has a file of its own. What is in a copy was posted by
    /// that block, so only its own is given back to be posted.
    pub(crate) fn open(
        dir: &Path,
        block: BlockKey,
        before: Option<BlockKey>,
    ) -> io::Result<(Self, Vec<ToPost>)> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let path = Self::path(dir, block);
        let before = before.filter(|before| *before != block);
        let is_new = before.is_some() && !path.try_exists()?;
        if let Some(before) = before.filter(|_| is_new) {
            copy(&Self::path(dir, before), &path)?;
        }
        let mut options = OpenOptions::new();
        let file = options.read(true).append(true).create(true).mode(0o600);
        let mut log = Self {
            file: file.open(path)?,
            begins: Vec::new(),
            rows: Vec::new(),
            ends: 0,
            newest: VecDeque::new(),
            members: Vec::new(),
            unknown: Vec::new(),
            done: HashMap::new(),
        };
        let posts = log.read_all()?;
        log.leave_out_unknown();
        Ok((log, if is_new { Vec::new() } else { posts }))
    }

    /// Read what is there. A last line without an end was being written when the
    /// computer stopped, and nobody heard that it was said.
    fn read_all(&mut self) -> io::Result<Vec<ToPost>> {
        let mut reader = BufReader::new(self.file.try_clone()?);
        let mut posts = Vec::new();
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes)? > 0 && bytes.last() == Some(&b'\n') {
            let kept: Kept = serde_json::from_slice(&bytes).map_err(|why| {
                let at = self.begins.len() + 1;
                io::Error::new(io::ErrorKind::InvalidData, format!("line {at}: {why}"))
            })?;
            posts.extend(self.take(kept, bytes.len()));
            bytes.clear();
        }
        self.file.set_len(self.ends)?;
        Ok(posts)
    }

    /// Say of each that it is out. Where that can't be written it is said the
    /// next time, and they get nothing all the same.
    fn leave_out_unknown(&mut self) {
        for member in std::mem::take(&mut self.unknown) {
            let asked = Asked {
                by: NOT_KNOWING.to_owned(),
                from: None,
                operation: OperationId::from_bytes(*member.block.as_bytes()),
            };
            if let Err(why) = self.add(asked, What::Removed(member)) {
                tracing::warn!("a chat can't say who is not in it any more: {why}");
            }
        }
    }

    /// Count a line that is in the file.
    fn take(&mut self, kept: Kept, length: usize) -> Option<ToPost> {
        let Kept {
            line,
            operation,
            from,
            is_checked,
        } = kept;
        self.begins.push(self.ends);
        let rows = u32::try_from(said([&line]).len()).unwrap_or(u32::MAX);
        self.rows.push(self.said().saturating_add(rows));
        self.ends += length as u64;
        self.done.insert(operation, line.at);
        self.newest.push_back(line.clone());
        if self.newest.len() > SHOWS {
            self.newest.pop_front();
        }
        match &line.what {
            What::Said(_) => {
                let others = self.members.iter();
                let others = others.filter(|member| Some(member.block) != from);
                let to: Vec<_> = others.cloned().collect();
                return (!to.is_empty()).then_some(ToPost {
                    line,
                    operation,
                    to,
                });
            }
            What::Added(member) => {
                self.leaves(member);
                // What runs in a block here is the owner's.
                let is_known = is_checked || from.is_some();
                let among = if is_known {
                    &mut self.members
                } else {
                    &mut self.unknown
                };
                among.push(member.clone());
            }
            What::Removed(member) => self.leaves(member),
        }
        None
    }

    fn leaves(&mut self, member: &Member) {
        self.members.retain(|one| one.block != member.block);
        self.unknown.retain(|one| one.block != member.block);
    }

    /// Whether that was done.
    pub(crate) fn had(&self, operation: OperationId) -> bool {
        self.done.contains_key(&operation)
    }

    /// Add a line. It is on the disk when this returns.
    pub(crate) fn add(&mut self, asked: Asked, what: What) -> io::Result<(Line, Option<ToPost>)> {
        let now = Timestamp::now();
        let kept = Kept {
            is_checked: matches!(what, What::Added(_)),
            line: Line {
                seq: self.last() + 1,
                at: now,
                by: asked.by,
                what,
            },
            operation: asked.operation,
            from: asked.from,
        };
        let mut bytes = serde_json::to_vec(&kept)?;
        bytes.push(b'\n');
        if self.ends + bytes.len() as u64 > MOST_BYTES {
            let full = "this chat is full: begin another";
            return Err(io::Error::new(io::ErrorKind::StorageFull, full));
        }
        let written = self.file.write_all(&bytes);
        if let Err(why) = written.and_then(|()| self.file.sync_data()) {
            // It was not said, so it must not be there after a restart either.
            self.file.set_len(self.ends)?;
            return Err(why);
        }
        let remembers = SignedDuration::from_millis(REMEMBER_MS.cast_signed());
        self.done
            .retain(|_, at| now.duration_since(*at) < remembers);
        let line = kept.line.clone();
        Ok((line, self.take(kept, bytes.len())))
    }

    pub(crate) const fn last(&self) -> u64 {
        self.begins.len() as u64
    }

    /// How many rows were said.
    fn said(&self) -> u32 {
        self.rows.last().copied().unwrap_or_default()
    }

    pub(crate) fn members(&self) -> &[Member] {
        &self.members
    }

    /// The newest lines, of which a client is shown as many as it can hold.
    pub(crate) fn newest(&self) -> impl DoubleEndedIterator<Item = &Line> {
        self.newest.iter()
    }

    pub(crate) fn page(&mut self, asked: After) -> io::Result<Page> {
        let first = asked.after.map_or_else(
            || self.begins.len().saturating_sub(SHOWS),
            |after| usize::try_from(after).unwrap_or(usize::MAX),
        );
        let mut page = Page {
            lines: Vec::new(),
            last: self.last(),
            members: self.members.clone(),
        };
        let Some(begins) = self.begins.get(first) else {
            return Ok(page);
        };
        self.file.seek(SeekFrom::Start(*begins))?;
        let mut size = 0;
        for line in BufReader::new((&self.file).take(self.ends - begins)).lines() {
            let line = line?;
            size += line.len();
            // One line is always less than that.
            if page.lines.len() == SHOWS || size > SHOWS_BYTES {
                break;
            }
            page.lines.push(serde_json::from_str::<Kept>(&line)?.line);
        }
        Ok(page)
    }

    /// The rows that end where `asked` says, those said since then left out.
    pub(crate) fn text(&mut self, asked: TextAsked) -> io::Result<TextBlock> {
        let last = self.said();
        let since = match asked.then {
            0 => 0,
            then => last.saturating_sub(then),
        };
        let up = asked.up.saturating_add(since);
        let none = TextBlock {
            up,
            last,
            ..TextBlock::default()
        };
        let Some(row) = last.checked_sub(up).and_then(|end| end.checked_sub(1)) else {
            return Ok(none);
        };
        // The line that this row is in, and those before it.
        let line = self.rows.partition_point(|rows| *rows <= row);
        let ends = self.begins.get(line + 1).copied().unwrap_or(self.ends);
        let before = &self.begins[..line];
        let first = before.partition_point(|begins| ends - begins > READS_BYTES);
        let begins = self.begins[first];
        self.file.seek(SeekFrom::Start(begins))?;
        let mut lines = Vec::new();
        for line in BufReader::new((&self.file).take(ends - begins)).lines() {
            lines.push(serde_json::from_str::<Kept>(&line?)?.line);
        }
        let below = last - self.rows[line];
        let block = said(&lines).block(up - below);
        Ok(TextBlock { up, last, ..block })
    }
}

/// What a search reads: who said what, and nothing else that happened.
fn said<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Rows {
    let mut all = String::new();
    for line in lines {
        if let What::Said(text) = &line.what {
            let _ = writeln!(all, "{}: {}", line.by, text.trim_end());
        }
    }
    Rows::new(&all)
}

/// Copy a file so that it is there whole or not at all.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let part = to.with_extension("part");
    let copied = match fs::copy(from, &part) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(()),
        copied => copied.and_then(|_| fs::rename(&part, to)),
    };
    if copied.is_err() {
        drop(fs::remove_file(&part));
    }
    copied
}
