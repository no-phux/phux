//! What is written down of a connection, for whoever has to find out why there
//! is none. The app's fixture keeps it, and `ios qualify` reads it.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::*;

const TARGET: &str = "phux_client_runtime::connection_diagnostics";

/// What the app's fixture keeps. It drops a row with any other phase.
const KEEPS: &str = include_str!("../../../../../clients/rune/ios/bridge/src/diagnostics.rs");

/// The rows of this process, by connection and attempt.
static ROWS: Mutex<BTreeMap<(u64, u64), Vec<String>>> = Mutex::new(BTreeMap::new());

struct Recorder;

#[derive(Default)]
struct Row {
    numbers: BTreeMap<&'static str, u64>,
    phase: String,
}

impl Visit for Row {
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.numbers.insert(field.name(), value);
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        assert_eq!(field.name(), "phase", "{value}");
        value.clone_into(&mut self.phase);
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        panic!("{field} may say anything: {value:?}");
    }
}

impl Subscriber for Recorder {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && metadata.target() == TARGET
    }

    fn event(&self, event: &Event<'_>) {
        if !self.enabled(event.metadata()) {
            return;
        }
        let mut row = Row::default();
        event.record(&mut row);
        let of = (row.numbers["connection"], row.numbers["attempt"]);
        let mut rows = ROWS.lock().unwrap_or_else(PoisonError::into_inner);
        rows.entry(of).or_default().push(row.phase);
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

fn records() {
    // The other test of this process may have been first.
    drop(tracing::subscriber::set_global_default(Recorder));
}

/// Wait until one attempt has passed all of these, in this order.
fn passes(phases: &[&str]) {
    until(&phases.join(", "), || {
        let rows = ROWS.lock().unwrap_or_else(PoisonError::into_inner);
        let all = rows.values().flatten();
        for phase in all {
            assert!(KEEPS.contains(&format!("\"{phase}\",")), "{phase} is lost");
        }
        let has = |attempt: &Vec<String>| {
            let mut came = attempt.iter();
            phases.iter().all(|phase| came.any(|one| one == phase))
        };
        rows.values().any(has).then_some(())
    });
}

#[test]
fn it_is_written_down_how_a_phone_came_to_its_computer() -> Tested {
    records();
    let mut paired = Paired::new()?;
    let (quic, web) = (paired.quic, paired.web);
    for (at, over) in [
        (format!("quic://{quic}"), "over_quic"),
        (format!("wss://{web}"), "over_ws"),
    ] {
        let mut phone = Phone::new(paired.target(&at)?)?;
        let session = phone.shows();
        let block = phone.opens(session)?;
        phone.computer.trace_input_ready();
        let keys = phone.types(block, "true");
        phone.are_done(keys);
        drop(phone);
        passes(&[
            "attempt_started",
            "dial_started",
            over,
            "dial_connected",
            "hello_sent",
            "hello_received",
            "answered_two",
            "hello_accepted",
            "topology_received",
            "topology_applied",
            "input_ready",
            "input_injected",
            "end_closed",
            "session_ended",
        ]);
    }
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

#[test]
fn it_is_written_down_that_only_a_1x_server_answered() -> Tested {
    records();
    let mut paired = Paired::at(Computer::old, |_| Ok(PHONE.to_owned()))?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    phone.is("a 1.x server", |state| *state == State::Old);
    passes(&[
        "over_quic",
        "dial_connected",
        "hello_sent",
        "answered_old",
        "beside_old",
        "dial_started",
        "end_dropped",
        "end_old",
    ]);
    drop(phone);
    let mut stop = paired.here.command(&["server", "stop", "--yes"]);
    let stop = stop.env("PHUX_SOCKET", paired.here.old());
    assert!(stop.status()?.success());
    paired.server.wait()?;
    Ok(())
}
