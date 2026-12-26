//! What one server process leaves the next, as bytes.
//!
//! [`TWO`], one line of JSON, what each run carries, and at the very end a
//! [`Memory`]. With [`TWO_WITH_COPIES`] the terminals come before all that,
//! and are read when somebody needs them. A descriptor is named by its number: it
//! is the same after the change.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;

use bytes::Bytes;
use phux_core::block::{BlockKey, CreatorName, Opaque};
use phux_resource::creator::{Input, Start};
use phux_terminal_api::TerminalEngineFactory;
use serde::{Deserialize, Serialize};

use super::memory::Memory;
use crate::creators::HandedOver;
use crate::server2::terminal::{Copies, How, can_go_on};
use crate::upgrade::{TWO, TWO_WITH_COPIES};

/// The line at the start.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Head {
    pub(super) listener: RawFd,
    pub(super) runs: Vec<Line>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tries: Vec<Tries>,
}

/// What comes after the runs, in the same order.
#[derive(Debug, Serialize, Deserialize)]
struct Tries {
    format: String,
    bytes: usize,
}

impl Tries {
    fn of(state: &Opaque) -> Self {
        Self {
            format: state.format.to_string(),
            bytes: state.bytes.len(),
        }
    }
}

/// One run that goes on. What it carries comes after the head, in the same
/// order.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Line {
    pub(super) creator: CreatorName,
    pub(super) start: Start,
    format: String,
    bytes: usize,
    pub(super) fds: Vec<RawFd>,
}

/// What was typed while nobody could take it.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Typed {
    pub(super) block: BlockKey,
    pub(super) input: Input,
}

/// Everything but the memory and how the file begins. `tries` are of no run:
/// the next program only says whether it can read them.
pub(super) fn write(
    listener: RawFd,
    runs: &BTreeMap<CreatorName, HandedOver>,
    tries: &[Opaque],
) -> serde_json::Result<Vec<u8>> {
    let carried = || {
        let creators = runs.iter();
        creators.flat_map(|(name, handed)| handed.carried.values().map(move |run| (name, run)))
    };
    let lines = carried().map(|(creator, run)| Line {
        creator: creator.clone(),
        start: run.start.clone(),
        format: run.carried.state.format.to_string(),
        bytes: run.carried.state.bytes.len(),
        fds: run.carried.fds.iter().map(AsRawFd::as_raw_fd).collect(),
    });
    let head = Head {
        listener,
        runs: lines.collect(),
        tries: tries.iter().map(Tries::of).collect(),
    };
    let mut file = serde_json::to_vec(&head)?;
    file.push(b'\n');
    for (_, run) in carried() {
        file.extend_from_slice(&run.carried.state.bytes);
    }
    for state in tries {
        file.extend_from_slice(&state.bytes);
    }
    Ok(file)
}

/// What comes after all else.
pub(super) fn write_memory(memory: &Memory) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(memory)
}

/// The head, what each run carries, and the memory, which a file that is only
/// looked at does not have yet.
pub(super) fn read(mut file: &File) -> Result<(Head, Vec<Opaque>, Memory), String> {
    let unread = |why: io::Error| why.to_string();
    file.rewind().map_err(unread)?;
    let mut start = [0; TWO.len()];
    file.read_exact(&mut start).map_err(unread)?;
    if start == TWO_WITH_COPIES {
        let mut end = [0; 8];
        file.read_exact(&mut end).map_err(unread)?;
        let end = SeekFrom::Start(u64::from_le_bytes(end));
        file.seek(end).map_err(unread)?;
    } else if start != TWO {
        return Err("it is of another kind".to_owned());
    }
    let mut rest = Vec::new();
    file.read_to_end(&mut rest).map_err(unread)?;
    let mut rest = Bytes::from(rest);
    let end = rest.iter().position(|byte| *byte == b'\n');
    let line = rest.split_to(end.ok_or("it is cut short")? + 1);
    let head: Head = serde_json::from_slice(&line).map_err(|why| why.to_string())?;
    let runs = head.runs.iter().map(|line| (&line.format, line.bytes));
    let tries = head.tries.iter().map(|tries| (&tries.format, tries.bytes));
    let mut carried = Vec::new();
    for (format, bytes) in runs.chain(tries) {
        if bytes > rest.len() {
            return Err("it is cut short".to_owned());
        }
        carried.push(Opaque {
            format: format.as_str().into(),
            bytes: rest.split_to(bytes),
        });
    }
    let memory = if rest.is_empty() {
        Ok(Memory::default())
    } else {
        serde_json::from_slice(&rest)
    };
    Ok((head, carried, memory.map_err(|why| why.to_string())?))
}

/// How a file begins in which terminals come before all else.
pub(super) fn begin() -> io::Result<Copies> {
    let mut file = tempfile::tempfile()?;
    file.write_all(TWO_WITH_COPIES)?;
    file.write_all(&[0; 8])?;
    let end = file.stream_position()?;
    Ok(Copies::new(file, end))
}

/// The whole file. When there are `copies`, `rest` comes behind them, in place
/// of what was there before.
pub(super) fn finish(how: &How, rest: &[u8]) -> io::Result<File> {
    match how {
        How::Picture => {
            let mut file = tempfile::tempfile()?;
            file.write_all(TWO)?;
            file.write_all(rest)?;
            Ok(file)
        }
        How::Engine(copies) => {
            let (file, end) = (copies.file(), copies.end());
            file.set_len(end)?;
            file.write_all_at(rest, end)?;
            file.write_all_at(&end.to_le_bytes(), TWO_WITH_COPIES.len() as u64)?;
            file.try_clone()
        }
    }
}

/// Whether this program could go on from such a file.
pub(crate) fn preflight(file: File, engine: &dyn TerminalEngineFactory) -> Result<(), String> {
    let (_, carried, _) = read(&file)?;
    can_go_on(&carried, &Arc::new(file), engine)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{self, Write as _};

    use bytes::Bytes;
    use phux_core::block::{BlockKey, HostKey};
    use phux_resource::creator::{Input, InputAct};
    use phux_terminal::TerminalEngine;

    use super::super::memory::Memory;
    use super::{Typed, preflight, read, write_memory};
    use crate::upgrade::{TWO, TWO_WITH_COPIES};

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn of(bytes: &[u8]) -> io::Result<File> {
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        Ok(file)
    }

    fn file(rest: &[&[u8]]) -> io::Result<File> {
        of(&[TWO, &rest.concat()].concat())
    }

    #[test]
    fn a_file_is_whole_or_refused() -> Tested {
        let start = serde_json::json!({
            "block": {
                "host": HostKey::from_bytes([1; 16]), "block": BlockKey::from_bytes([2; 16]),
            }, "run": 1, "flavor": "shell",
            "options": {"format": "a/1", "bytes": ""},
        });
        let run = serde_json::json!({
            "creator": "acme.app", "start": start, "format": "b/1", "bytes": 3, "fds": [9],
        });
        let head = serde_json::json!({"listener": 7, "runs": [run]}).to_string();
        let head = head.as_bytes();

        let typed = Typed {
            block: BlockKey::from_bytes([2; 16]),
            input: Input {
                format: "text/plain".parse()?,
                body: Bytes::from_static(b"\xffz").into(),
                act: InputAct::Typed,
                operation: None,
                quiet_ms: None,
                for_reader: None,
            },
        };
        let input = typed.input.clone();
        let mut memory = Memory::default();
        memory.typed.push(typed);
        let last = write_memory(&memory)?;
        let (read_head, carried, memory) = read(&file(&[head, b"\na\nc", &last])?)?;
        assert_eq!((read_head.listener, &read_head.runs[0].fds), (7, &vec![9]));
        assert_eq!(carried[0].bytes, "a\nc");
        assert_eq!(memory.typed[0].input, input);
        preflight(file(&[head, b"\na\nc"])?, &TerminalEngine)?;
        let end = (TWO_WITH_COPIES.len() as u64 + 8 + 6).to_le_bytes();
        let copies = [TWO_WITH_COPIES, &end, b"copies", head, b"\na\nc"].concat();
        let (_, carried, _) = read(&of(&copies)?)?;
        assert_eq!(carried[0].bytes, "a\nc");

        let bad: [&[&[u8]]; 5] = [
            &[],
            &[head],
            &[b"{}\n"],
            &[head, b"\nab"],
            &[head, b"\nabcd"],
        ];
        for bad in bad {
            preflight(file(bad)?, &TerminalEngine).unwrap_err();
        }
        preflight(of(&[head, b"\nabc"].concat())?, &TerminalEngine).unwrap_err();
        Ok(())
    }
}
