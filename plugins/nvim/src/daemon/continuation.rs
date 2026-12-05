//! Fast owner-only continuation lane. It cannot select another window and
//! cannot be blocked behind a deferred fence RPC waiting on a mapping prefix.
use super::Daemon;
use rmpv::Value;
use std::time::{Duration, Instant};

pub(super) enum Request {
    Mode { id: u32, group: u64 },
    Keys { id: u32, expected: usize },
}

impl Daemon {
    pub(super) fn pump_continuation(&mut self) {
        if self.continuation_req.is_some() || Instant::now() < self.continuation_retry {
            return;
        }
        if !self.delivery.awaiting_fence() || !self.delivery.has_continuation() {
            return;
        }
        if !self.delivery_target_live() {
            return;
        }
        let id = self.nvim.request("nvim_get_mode", vec![]);
        self.continuation_req = Some(Request::Mode {
            id,
            group: self.delivery.group(),
        });
        self.nvim.flush();
    }

    pub(super) fn continuation_response(&mut self, id: u32, ok: bool, result: &Value) -> bool {
        let matched = match self.continuation_req {
            Some(Request::Mode { id: request, .. } | Request::Keys { id: request, .. }) => {
                request == id
            }
            None => false,
        };
        if !matched {
            return false;
        }
        let request = self.continuation_req.take().expect("matched continuation");
        match request {
            Request::Mode { group, .. } => self.owner_mode(group, ok, result),
            Request::Keys { expected, .. } => {
                if !ok || result.as_u64() != Some(expected as u64) {
                    eprintln!("phux-nvim: owner continuation failed; remaining input refused");
                    self.done = true;
                }
            }
        }
        self.pump_delivery();
        true
    }

    fn owner_mode(&mut self, group: u64, ok: bool, result: &Value) {
        self.continuation_retry = Instant::now() + Duration::from_millis(20);
        if !ok {
            self.done = true;
            return;
        }
        if group != self.delivery.group() || !needs_continuation(result) {
            return;
        }
        if !self.delivery_target_live() {
            return;
        }
        let Some((_pane, key)) = self.delivery.continuation() else {
            return;
        };
        let expected = key.len();
        let id = self.nvim.request("nvim_input", vec![key.into()]);
        self.continuation_req = Some(Request::Keys { id, expected });
        self.nvim.flush();
    }
}

fn field<'a>(result: &'a Value, name: &str) -> Option<&'a Value> {
    result
        .as_map()?
        .iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
}

fn needs_continuation(result: &Value) -> bool {
    if field(result, "blocking").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let mode = field(result, "mode").and_then(Value::as_str).unwrap_or("");
    mode.starts_with("no") || matches!(mode, "ic" | "ix" | "c")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_mapping_execution_is_not_a_prefix_but_operators_and_completion_are() {
        let mode = |name: &str, blocking: bool| {
            Value::Map(vec![
                ("mode".into(), name.into()),
                ("blocking".into(), blocking.into()),
            ])
        };
        assert!(!needs_continuation(&mode("n", false)));
        assert!(!needs_continuation(&mode("i", false)));
        assert!(needs_continuation(&mode("i", true)));
        assert!(needs_continuation(&mode("n", true)));
        assert!(needs_continuation(&mode("no", false)));
        assert!(needs_continuation(&mode("ic", false)));
    }
}
