//! How a creator keeps to what it may send.

use std::collections::VecDeque;

use serde_json::Value;

/// Lines on their way to phux. Every one costs its length, and what can't be
/// paid for waits, in order.
#[derive(Debug, Clone, Default)]
pub(super) struct Mouth {
    credit: usize,
    waiting: VecDeque<String>,
}

impl Mouth {
    /// Room for this many more bytes.
    pub(super) fn fill(&mut self, bytes: &Value) {
        let bytes = bytes.as_u64().unwrap_or_default();
        let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
        self.credit = self.credit.saturating_add(bytes);
    }

    pub(super) fn say(&mut self, message: &Value) {
        self.waiting.push_back(message.to_string());
    }

    /// Whatever can go now.
    pub(super) fn flush(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(line) = self.waiting.front() {
            let Some(left) = self.credit.checked_sub(line.len()) else {
                break;
            };
            self.credit = left;
            out.extend(self.waiting.pop_front());
        }
        out
    }
}
