//! The cells' fixture server: it hears what the phone sent and answers
//! late.

use std::collections::{HashMap, HashSet};

use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};
use phux_wire_fixtures::{bootstrap_frames, decode_one};

use super::{SERVER_SIZE, SESSIONS};

/// The fixture server: what it heard, answered `delay` seconds later.
pub(super) struct Server {
    pub(super) delay: f64,
    pub(super) due: Vec<(f64, Vec<FrameKind>)>,
    pub(super) sizes: HashMap<ResourceId, (u16, u16)>,
    pub(super) streamed: HashSet<ResourceId>,
    pub(super) ids: u64,
    /// What it was asked, and when: a terminal attached (`true`) or
    /// resized (`false`).
    pub(super) asked: Vec<(f64, bool, ResourceId)>,
    /// The terminals a key was typed to, in order.
    pub(super) typed: Vec<ResourceId>,
}

impl Server {
    /// Hear what `client` sent by `clock`, and deliver what is due.
    pub(super) fn pump(&mut self, client: &Client, clock: f64) {
        let heard: Vec<FrameKind> = client
            .take_outbound()
            .iter()
            .map(|bytes| decode_one(bytes))
            .collect();
        let mut answer = Vec::new();
        for frame in heard {
            self.hear(frame, clock, &mut answer);
        }
        if !answer.is_empty() {
            self.due.push((clock + self.delay, answer));
        }
        let (ready, later) = std::mem::take(&mut self.due)
            .into_iter()
            .partition::<Vec<_>, _>(|(at, _)| *at <= clock + 1e-9);
        self.due = later;
        for frame in ready.into_iter().flat_map(|(_, frames)| frames) {
            client.feed(frame).expect("the server's frame");
        }
    }

    fn hear(&mut self, frame: FrameKind, clock: f64, answer: &mut Vec<FrameKind>) {
        match frame {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } => {
                answer.push(ok(request_id));
                self.asked.push((clock, true, terminal_id.clone()));
                self.streamed.insert(terminal_id.clone());
                answer.extend(self.frame_of(&terminal_id));
            }
            FrameKind::Command {
                request_id,
                command: Command::DetachResource { terminal_id, .. },
            } => {
                answer.push(ok(request_id));
                self.streamed.remove(&terminal_id);
            }
            FrameKind::Command {
                request_id,
                command: Command::GetScreen { terminal_id, .. },
            } => {
                let lines: Vec<String> = screen(&terminal_id, 12);
                let json = serde_json::json!({ "lines": lines }).to_string();
                answer.push(phux_wire_fixtures::command_value(
                    request_id,
                    CommandValue::Json(json),
                ));
            }
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                ..
            } => {
                self.asked.push((clock, false, terminal_id.clone()));
                let was = self.sizes.insert(terminal_id.clone(), (cols, rows));
                if was != Some((cols, rows)) && self.streamed.contains(&terminal_id) {
                    answer.extend(self.frame_of(&terminal_id));
                }
            }
            FrameKind::InputKey { terminal_id, .. } => self.typed.push(terminal_id),
            _ => {}
        }
    }

    /// `terminal`'s whole screen at its size, on a fresh stream.
    fn frame_of(&mut self, terminal: &ResourceId) -> [FrameKind; 3] {
        self.ids += 1;
        let (cols, rows) = self.sizes.get(terminal).copied().unwrap_or(SERVER_SIZE);
        let payload = screen(terminal, usize::from(rows)).join("\r\n");
        bootstrap_frames(terminal, [self.ids; 2], [cols, rows], payload.as_bytes())
    }
}

fn ok(request_id: u32) -> FrameKind {
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::Ok,
    }
}

/// What `terminal` shows: its session's name down every row, so a frame
/// says whose screen it is.
pub(super) fn screen(terminal: &ResourceId, rows: usize) -> Vec<String> {
    let n = terminal.local_id().unwrap_or(1) as usize;
    let session = SESSIONS.get(n - 1).copied().unwrap_or("budget");
    (0..rows)
        .map(|row| format!("{session} {row:02} ~/work/{session} $ make check"))
        .collect()
}
