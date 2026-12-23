//! What only a memory of the history can judge: what is gone stays gone, and
//! a request sent again is answered as the first time and does nothing.

use std::collections::BTreeSet;

use phux_core::block::Model;
use phux_core::{Delta, Org, Reply, Transition};
use serde_json::Value;

use super::{Kind, Report};

/// Everything 1.x has removed, by the text of its key.
#[derive(Default, Debug)]
pub(super) struct Gone(BTreeSet<String>);

fn text(key: &impl serde::Serialize) -> String {
    let key = serde_json::to_value(key).unwrap_or_default();
    key.as_str().unwrap_or_default().to_owned()
}

impl Gone {
    pub(super) fn note(&mut self, transition: &Transition) {
        for delta in &transition.deltas {
            match delta {
                Delta::RemoveResource(key) => self.0.insert(text(key)),
                Delta::DeleteSession(key) => self.0.insert(text(key)),
                // An undone removal.
                Delta::PutSession(row) => self.0.remove(&text(&row.key)),
                Delta::PutResource(row) => self.0.remove(&text(&row.key)),
                Delta::PutArrangement(_) | Delta::DeleteArrangement(_) => continue,
            };
        }
    }

    /// Every record of the model that still names something gone, and every
    /// answer it kept: 1.x has those.
    pub(super) fn check(&self, model: &Model, report: &mut Report) {
        let rows = model.clone().into_rows();
        for _ in &rows.receipts {
            report.add(Kind::OwnAnswer);
        }
        let mut told = BTreeSet::new();
        let row = |row: Result<Value, serde_json::Error>, told: &mut BTreeSet<String>| {
            texts(&row.unwrap_or_default(), told);
        };
        for one in &rows.sessions {
            row(serde_json::to_value(one), &mut told);
        }
        for one in &rows.tabs {
            row(serde_json::to_value(one), &mut told);
        }
        for one in &rows.blocks {
            row(serde_json::to_value(one), &mut told);
        }
        for one in &rows.stops {
            row(serde_json::to_value(one), &mut told);
        }
        for one in &rows.externals {
            row(serde_json::to_value(one), &mut told);
        }
        for _ in told.intersection(&self.0) {
            report.add(Kind::NamesGone);
        }
    }
}

/// Every text in a row but what a pane runs in: that ties nothing, and may
/// name what 1.x itself still names.
fn texts(value: &Value, told: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            told.insert(text.clone());
        }
        Value::Array(all) => all.iter().for_each(|value| texts(value, told)),
        Value::Object(all) => {
            let ties = all.iter().filter(|(name, _)| *name != "runs_in");
            ties.for_each(|(_, value)| texts(value, told));
        }
        _ => {}
    }
}

/// What 1.x answered must be in the model under the same key, as it says.
pub(super) fn is_there(reply: &Reply, org: &Org, model: &Model) -> bool {
    let (session, resource) = match reply {
        Reply::Ok { created, .. } | Reply::Accepted { created } => {
            (created.session, created.resource)
        }
        Reply::Ensured { session, .. } => (Some(*session), None),
    };
    let block = |key: phux_core::ResourceKey| {
        let key = phux_core::block::BlockKey::from_bytes(*key.as_bytes());
        model.block(key).is_some()
    };
    // One that ended at once is in neither.
    let resource = resource.filter(|key| org.resource(key).is_some());
    let session = session.filter(|key| {
        let row = org.session(key);
        row.is_some_and(|row| row.lifetime == phux_core::SessionLifetime::Persistent)
    });
    resource.is_none_or(block) && session.is_none_or(|key| model.session(key).is_some())
}
