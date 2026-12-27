//! A follower across a replacement generation: overlap is deduplicated and
//! an evicted window ends the follow with the gap.

use super::*;

fn record_line(seq: u64) -> String {
    format!("{{\"seq\":{seq},\"ts_ms\":{seq},\"type\":\"stop\",\"data\":{{}}}}\n")
}
