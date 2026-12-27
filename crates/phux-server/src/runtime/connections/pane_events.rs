//! Pane event drains: journaling a pane's engine events (ADR-0123) and
//! folding its agent-state reports into the `phux.agent/v1` record.

#[cfg(test)]
mod pane_event_drain_tests;
