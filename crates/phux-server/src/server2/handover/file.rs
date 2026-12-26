//! What one server process leaves the next, as bytes.
//!
//! [`TWO`], one line of JSON, what each run carries, and at the very end a
//! [`Memory`]. A descriptor is named by its number: it is the same after
//! the change.

use std::collections::BTreeMap;
use std::os::fd::{AsRawFd, RawFd};

use bytes::Bytes;
use phux_core::block::{BlockKey, CreatorName, Opaque};
use phux_resource::creator::{Input, Start};
use phux_terminal_api::TerminalEngineFactory;
use serde::{Deserialize, Serialize};

use super::memory::Memory;
use crate::creators::HandedOver;
use crate::server2::terminal::can_go_on;
use crate::upgrade::TWO;

/// The line at the start.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Head {
    pub(super) listener: RawFd,
    pub(super) runs: Vec<Line>,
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

/// Everything but the memory.
pub(super) fn write(
    listener: RawFd,
    runs: &BTreeMap<CreatorName, HandedOver>,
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
    };
    let mut file = TWO.to_vec();
    file.extend(serde_json::to_vec(&head)?);
    file.push(b'\n');
    for (_, run) in carried() {
        file.extend_from_slice(&run.carried.state.bytes);
    }
    Ok(file)
}

/// What comes after all else.
pub(super) fn write_memory(memory: &Memory) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(memory)
}

/// The head, what each run carries, and the memory, which a file that is only
/// looked at does not have yet.
pub(super) fn read(file: &Bytes) -> Result<(Head, Vec<Opaque>, Memory), String> {
    if !file.starts_with(TWO) {
        return Err("it is of another kind".to_owned());
    }
    let mut rest = file.slice(TWO.len()..);
    let end = rest.iter().position(|byte| *byte == b'\n');
    let line = rest.split_to(end.ok_or("it is cut short")? + 1);
    let head: Head = serde_json::from_slice(&line).map_err(|why| why.to_string())?;
    let mut carried = Vec::new();
    for line in &head.runs {
        if line.bytes > rest.len() {
            return Err("it is cut short".to_owned());
        }
        carried.push(Opaque {
            format: line.format.as_str().into(),
            bytes: rest.split_to(line.bytes),
        });
    }
    let memory = if rest.is_empty() {
        Ok(Memory::default())
    } else {
        serde_json::from_slice(&rest)
    };
    Ok((head, carried, memory.map_err(|why| why.to_string())?))
}

/// Whether this program could go on from such a file.
pub(crate) fn preflight(file: &Bytes, engine: &dyn TerminalEngineFactory) -> Result<(), String> {
    let (_, carried, _) = read(file)?;
    can_go_on(&carried, engine)
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use phux_core::block::{BlockKey, HostKey};
    use phux_resource::creator::{Input, InputAct};
    use phux_terminal::TerminalEngine;

    use super::super::memory::Memory;
    use super::{Typed, preflight, read, write_memory};
    use crate::upgrade::TWO;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn file(rest: &[&[u8]]) -> Bytes {
        [TWO, &rest.concat()].concat().into()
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
            },
        };
        let input = typed.input.clone();
        let mut memory = Memory::default();
        memory.typed.push(typed);
        let last = write_memory(&memory)?;
        let (read_head, carried, memory) = read(&file(&[head, b"\na\nc", &last]))?;
        assert_eq!((read_head.listener, &read_head.runs[0].fds), (7, &vec![9]));
        assert_eq!(carried[0].bytes, "a\nc");
        assert_eq!(memory.typed[0].input, input);
        preflight(&file(&[head, b"\na\nc"]), &TerminalEngine)?;

        let bad: [&[&[u8]]; 5] = [
            &[],
            &[head],
            &[b"{}\n"],
            &[head, b"\nab"],
            &[head, b"\nabcd"],
        ];
        for bad in bad {
            preflight(&file(bad), &TerminalEngine).unwrap_err();
        }
        preflight(&[head, b"\nabc"].concat().into(), &TerminalEngine).unwrap_err();
        Ok(())
    }
}
