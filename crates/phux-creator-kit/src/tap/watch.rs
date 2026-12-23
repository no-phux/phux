//! What the tap makes of each line.

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phux_core::block::{BlockKey, CreatorGeneration, RunId};
use serde_json::{Value, json};

use super::{Passed, Tapped, Trouble};

/// What was seen on one connection.
#[derive(Debug, Default)]
pub(super) struct Watched {
    pub(super) generation: Option<CreatorGeneration>,
    pub(super) declaration: Option<Value>,
    pub(super) listed: bool,
    lines: usize,
    credit: u64,
    /// What fences cost, to give back at once whatever else is held.
    fences: u64,
    /// Runs whose block is gone, as the creator was told.
    closed: BTreeSet<(BlockKey, RunId)>,
}

/// Messages that say what became of a run whose block is gone.
const SETTLES: [&str; 3] = ["block_ended", "block_withdraw", "block_lost"];

fn run_of(message: &Value) -> Option<(BlockKey, RunId)> {
    let block = message["block"].as_str()?.parse().ok()?;
    Some((block, RunId(message["run"].as_u64()?)))
}

impl Tapped {
    pub(super) fn pass(&mut self, line: String, core_said: bool) -> Passed {
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            self.faults
                .push("said something that is not JSON".to_owned());
            return Passed::On(line);
        };
        let what = message["type"].as_str().unwrap_or_default().to_owned();
        if what == "unsupported"
            && let Some(passed) = self.fenced(&message, core_said, &line)
        {
            return passed;
        }
        if what != "credit" {
            let who = if core_said { "core" } else { "the creator" };
            self.said.push(format!("{who} said {what}"));
        }
        if core_said {
            return self.core_said(&mut message, &what, line);
        }
        self.creator_said(&message, &what, line)
    }

    /// Whether the line breaks now that a message went through.
    pub(super) fn breaks_after(&mut self, core_said: bool) -> bool {
        let breaks = !core_said && self.trouble == Some(Trouble::After(self.now.lines));
        if breaks {
            self.trouble = None;
        }
        breaks
    }

    fn breaks(&mut self, on: Trouble) -> bool {
        let breaks = self.trouble == Some(on);
        if breaks {
            self.trouble = None;
        }
        breaks
    }

    /// Bytes to give back now.
    pub(super) fn credit_due(&mut self) -> Option<u64> {
        let window = self.window?;
        let fences = std::mem::take(&mut self.now.fences);
        if fences > 0 {
            self.now.credit += fences;
            return Some(fences);
        }
        let held = self.holds && self.now.listed;
        let worth = self.owed > 0 && (self.owed >= window / 4 || self.now.credit < window / 4);
        if held || !worth {
            return None;
        }
        let bytes = std::mem::take(&mut self.owed);
        self.now.credit += bytes;
        Some(bytes)
    }

    fn core_said(&mut self, message: &mut Value, what: &str, line: String) -> Passed {
        let run = run_of(message);
        match what {
            "creator_ready" => {
                let generation = message["generation"].as_u64();
                self.now.generation = generation.map(CreatorGeneration);
                if let Some(window) = self.window {
                    // The window comes first: nothing longer could be sent.
                    let limits = &mut message["limits"];
                    limits["credit"] = json!(window);
                    for name in ["line", "record", "snapshot", "event"] {
                        let limit = limits[name].as_u64().unwrap_or(window);
                        limits[name] = json!(limit.min(window));
                    }
                }
                self.now.credit = message["limits"]["credit"].as_u64().unwrap_or_default();
            }
            "creator_refused" => self.faults.push(format!("refused: {}", message["why"])),
            "refused" if run.is_none_or(|run| !self.now.closed.contains(&run)) => {
                let fault = format!("{} was refused: {}", message["what"], message["why"]);
                self.faults.push(fault);
            }
            "block_closed" => self.now.closed.extend(run),
            "credit" if self.window.is_some() => return Passed::Kept,
            "credit" => self.now.credit += message["bytes"].as_u64().unwrap_or_default(),
            "block_start" => {
                let start = &message["start"];
                let block = start["block"]["block"]
                    .as_str()
                    .and_then(|key| key.parse().ok());
                let run = start["run"].as_u64().map(RunId);
                if let Some(key) = block.zip(run) {
                    self.starts.insert(key, message.clone());
                }
                if self.breaks(Trouble::StartUndelivered) {
                    return Passed::Broken;
                }
            }
            _ => {}
        }
        if self.window.is_some() && what == "creator_ready" {
            return Passed::On(message.to_string());
        }
        Passed::On(line)
    }

    fn creator_said(&mut self, message: &Value, what: &str, line: String) -> Passed {
        self.now.lines += 1;
        if what == "creator_register" {
            self.now.declaration = Some(message["declaration"].clone());
            return Passed::On(line);
        }
        self.spend(&line);
        if self.gives_access_away(message, &line) {
            self.faults.push("it gave away a run's access".to_owned());
        }
        let run = run_of(message);
        if let Some(run) = run {
            if SETTLES.contains(&what) {
                if self.now.closed.remove(&run) {
                    self.over.insert(run);
                    self.settled.push((run.0, what.to_owned()));
                }
            } else if what != "run_resumed" && self.over.contains(&run) {
                self.late += 1;
            }
        }
        match what {
            "list_done" => self.now.listed = true,
            "unsupported" => {
                let what = message["what"].as_str().unwrap_or_default();
                self.unknown.push(what.to_owned());
                // Core never asked, so it must not wonder.
                return Passed::Kept;
            }
            "block_ended" if self.breaks(Trouble::EndUnheard) => return Passed::Broken,
            "block_started" | "block_failed" if self.breaks(Trouble::StartUnanswered) => {
                return Passed::Broken;
            }
            _ => {}
        }
        let own = match what {
            "answer_taken" => {
                let operation = message["operation"].as_str().unwrap_or_default();
                format!("answer {operation}")
            }
            "block_started" | "block_failed" => {
                run.map_or_else(String::new, |(block, run)| format!("start {block} {run}"))
            }
            _ => format!("request {}", message["request"]),
        };
        if let Some(wait) = self.answers.remove(&own) {
            drop(wait.send(message.clone()));
            return Passed::Kept;
        }
        Passed::On(line)
    }

    /// A fence is the tap's own, and no part of what is held back.
    pub(super) fn spend_on_fence(&mut self, line: &str) {
        let owed = self.owed;
        self.spend(line);
        self.now.fences += self.owed - owed;
        self.owed = owed;
    }

    fn spend(&mut self, line: &str) {
        let cost = line.len() as u64;
        self.owed += cost;
        let had = self.now.credit;
        self.now.credit = had.saturating_sub(cost);
        if had < cost {
            self.faults
                .push(format!("sent {cost} bytes with {had} of credit"));
        }
    }

    /// Whether anything a creator says holds what a run was given to come in
    /// by. It belongs in that run's program and nowhere else.
    fn gives_access_away(&self, message: &Value, line: &str) -> bool {
        let accesses = self.starts.values().map(|start| &start["start"]["access"]);
        let secrets: Vec<_> = accesses
            .flat_map(|access| [&access["socket"], &access["token"]])
            .filter_map(Value::as_str)
            .collect();
        let holds = |text: &str| secrets.iter().any(|secret| text.contains(secret));
        if secrets.is_empty() {
            return false;
        }
        holds(line) || bodies(message).iter().any(|body| holds(body))
    }
}

/// Every text in a message that is base64, decoded.
fn bodies(message: &Value) -> Vec<String> {
    match message {
        Value::String(text) => {
            let bytes = STANDARD.decode(text).unwrap_or_default();
            vec![String::from_utf8_lossy(&bytes).into_owned()]
        }
        Value::Array(members) => members.iter().flat_map(bodies).collect(),
        Value::Object(fields) => fields.values().flat_map(bodies).collect(),
        _ => Vec::new(),
    }
}
