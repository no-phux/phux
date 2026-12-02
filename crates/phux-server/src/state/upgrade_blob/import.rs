//! Merging the carried records into a fresh organization.

#[allow(
    unused_imports,
    reason = "the parent's namespace is shared across this split"
)]
use super::*;

/// Merge a blob's carried records with `current`: records the store already
/// holds win; carried records it lacks are added. With nothing loaded from
/// a store (an in-memory store), the carried authority is adopted whole.
/// Returns the merged organization and the blob's keys by wire id.
pub(in crate::state) fn merge_carried(
    current: &Org,
    loaded: bool,
    carried: &OrgBlob,
    blob: &StateBlob,
    instance: phux_core::InstanceId,
) -> Result<(Org, Keyed), RebuildError> {
    let org = if loaded {
        let mut sessions: HashMap<SessionKey, Session> =
            current.sessions().map(|s| (s.key, s.clone())).collect();
        let mut resources: HashMap<ResourceKey, Resource> =
            current.resources().map(|r| (r.key, r.clone())).collect();
        let mut arrangements: HashMap<ArrangementKey, Arrangement> =
            current.arrangements().map(|a| (a.key, a.clone())).collect();
        for s in &carried.sessions {
            if let std::collections::hash_map::Entry::Vacant(slot) = sessions.entry(s.key) {
                slot.insert(s.clone());
                for r in carried.resources.iter().filter(|r| r.session == s.key) {
                    resources.entry(r.key).or_insert_with(|| r.clone());
                }
                if let Some(a) = s
                    .arrangement
                    .and_then(|k| carried.arrangements.iter().find(|a| a.key == k))
                {
                    arrangements.entry(a.key).or_insert_with(|| a.clone());
                }
            }
        }
        Org::restore(
            *current.authority(),
            instance,
            sessions.into_values(),
            resources.into_values(),
            arrangements.into_values(),
            current.receipts().cloned(),
        )?
    } else {
        Org::restore(
            carried.authority,
            instance,
            carried.sessions.iter().cloned(),
            carried.resources.iter().cloned(),
            carried.arrangements.iter().cloned(),
            std::iter::empty(),
        )?
    };
    let mut keyed = Keyed {
        sessions: HashMap::new(),
        panes: HashMap::new(),
        resources: HashMap::new(),
    };
    for s in &blob.sessions {
        let key = s
            .key
            .or_else(|| org.session_by_name(&s.name).map(|r| r.key))
            .ok_or(RebuildError::DanglingRef {
                kind: "session key",
                id: s.wire_id,
            })?;
        keyed.sessions.insert(s.wire_id, key);
    }
    for p in &blob.panes {
        let key = p.key.ok_or(RebuildError::DanglingRef {
            kind: "pane key",
            id: p.wire_id,
        })?;
        keyed.panes.insert(p.wire_id, key);
    }
    let carried = blob
        .agent_sessions
        .iter()
        .filter_map(|a| Some((a.wire_id, a.key?)))
        .chain(blob.documents.iter().map(|d| (d.wire_id, d.key)));
    keyed.resources.extend(carried);
    Ok((org, keyed))
}
