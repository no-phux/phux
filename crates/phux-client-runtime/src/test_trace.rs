//! A tracing subscriber that records connection diagnostics for tests.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::connection::AttemptTrace;

/// Every `connection_diagnostics` event as a JSON object, the attempt trace
/// current when it fired, and an optional sleep after `dial_started`.
#[derive(Clone, Default)]
pub(crate) struct Recorded(
    pub(crate) Arc<Mutex<Vec<serde_json::Value>>>,
    pub(crate) Arc<Mutex<Vec<AttemptTrace>>>,
    Option<Duration>,
);

impl Recorded {
    pub(crate) fn delaying_dial(delay: Duration) -> Self {
        Self(Arc::default(), Arc::default(), Some(delay))
    }

    /// A copy of every recorded event.
    pub(crate) fn rows(&self) -> Vec<serde_json::Value> {
        self.0.lock().unwrap().clone()
    }

    /// The `phase` of every recorded event, in order.
    pub(crate) fn phases(&self) -> Vec<String> {
        self.rows()
            .iter()
            .map(|row| row["phase"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Whether any recorded event carries a `private-` sentinel.
    pub(crate) fn leaks_private(&self) -> bool {
        serde_json::to_string(&self.rows())
            .unwrap()
            .contains("private-")
    }
}

#[derive(Default)]
struct Fields(serde_json::Map<String, serde_json::Value>);

impl tracing::field::Visit for Fields {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        self.0.insert(field.name().to_owned(), value.into());
    }
    fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
}

impl tracing::Subscriber for Recorded {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.is_event() && metadata.target() == "phux_client_runtime::connection_diagnostics"
    }
    fn event(&self, event: &tracing::Event<'_>) {
        if self.enabled(event.metadata()) {
            let mut fields = Fields::default();
            event.record(&mut fields);
            if fields.0["phase"] == "dial_started"
                && let Some(delay) = self.2
            {
                std::thread::sleep(delay);
            }
            self.0.lock().unwrap().push(fields.0.into());
            if let Some(current) = AttemptTrace::current() {
                self.1.lock().unwrap().push(current);
            }
        }
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}
