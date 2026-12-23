//! Waiting until nothing is on its way.
//!
//! Time does not show that: a line may take longer than anyone waits. Order
//! does. A message nobody knows goes to the creator, which must answer that
//! it does not know it. That answer goes on to core as another such message,
//! and core must answer the same. Lines keep their order, so by then each has
//! taken everything that was said to it before.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Passed, Tap, Tapped};
use crate::PATIENCE;

const FENCE: &str = "kit_fence_";

/// The fences of one connection.
#[derive(Debug, Default)]
pub(super) struct Fences {
    sent: u64,
    back: u64,
    /// One was not answered. No more are sent: each would be waited for.
    is_deaf: bool,
}

impl Tap {
    /// Wait until the creator and core took everything there was and had
    /// nothing more to say. One that never stops talking is waited for a
    /// while, and so is one that does not answer.
    pub(crate) async fn quiet(&self) {
        let wait = async {
            loop {
                let before = self.0.borrow().said.len();
                if !self.fence().await || self.0.borrow().said.len() == before {
                    return;
                }
            }
        };
        drop(tokio::time::timeout(PATIENCE, wait).await);
    }

    /// Send one message round and wait for it. `false` when the line is
    /// over or nobody answers.
    async fn fence(&self) -> bool {
        // Nothing may come before it registered.
        if !self.reaches(|tapped| tapped.now.listed).await {
            return false;
        }
        let (n, to_creator) = {
            let mut tapped = self.0.borrow_mut();
            if tapped.fences.is_deaf {
                return false;
            }
            tapped.fences.sent += 1;
            (tapped.fences.sent, tapped.to_creator.clone())
        };
        let line = json!({"type": format!("{FENCE}{n}")}).to_string();
        let Some(to_creator) = to_creator else {
            return false;
        };
        let sent = tokio::time::timeout(PATIENCE, to_creator.send(line)).await;
        let is_back = matches!(sent, Ok(Ok(()))) && self.reaches(|now| now.fences.back >= n).await;
        if !is_back {
            self.0.borrow_mut().fences.is_deaf = true;
        }
        is_back
    }

    /// Wait until it is so, but not once the line is over.
    async fn reaches(&self, so: impl Fn(&Tapped) -> bool) -> bool {
        let wait = async {
            loop {
                let (is_so, is_over) = {
                    let tapped = self.0.borrow();
                    (so(&tapped), tapped.is_over)
                };
                if is_so || is_over {
                    return is_so;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        tokio::time::timeout(PATIENCE, wait).await.unwrap_or(false)
    }
}

impl Tapped {
    /// Pass a fence on, if this answer is to one.
    pub(super) fn fenced(&mut self, answer: &Value, core_said: bool, line: &str) -> Option<Passed> {
        let what = answer["what"].as_str().unwrap_or_default();
        let n = what.strip_prefix(FENCE)?.parse().ok()?;
        if core_said {
            self.fences.back = n;
            return Some(Passed::Kept);
        }
        // As long as the answer was: it is what core gives credit back for.
        let on = json!({"type": what}).to_string();
        self.spend_on_fence(line);
        Some(Passed::On(format!("{on:<width$}", width = line.len())))
    }
}
