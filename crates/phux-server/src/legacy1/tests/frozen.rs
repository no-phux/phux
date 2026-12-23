//! Every store and handoff a released server left, as a block model.

use std::error::Error;

use phux_core::block::Home;
use phux_core::{InstanceId, Org};

use super::super::Kept;
use super::super::take::block_key;
use super::random::goes_on_from;
use crate::org_store::{OrgStore as _, SqliteOrgStore};
use crate::upgrade::blob::StateBlob;

type Outcome = Result<(), Box<dyn Error>>;

const SERVER: InstanceId = InstanceId::from_bytes([1; 16]);

/// It makes a model with every resource in it, and what is done to it next is
/// followed.
fn becomes_a_model(name: &str, org: &Org) -> Result<usize, String> {
    let kept = Kept::start(org);
    let model = kept.model().map_err(|lost| format!("{name}: {lost}"))?;
    for old in org.resources() {
        if model.block(block_key(old.key)).is_none() {
            return Err(format!("{name}: {} is missing", old.key));
        }
    }
    let far = model
        .blocks()
        .filter(|block| matches!(block.home, Home::Unmatched { .. }));
    let far = far.count();
    goes_on_from(org).map_err(|why| format!("{name}: {why}"))?;
    Ok(far)
}

#[test]
fn every_frozen_store_becomes_a_model() -> Outcome {
    let mut far = 0;
    let fixtures = phux_frozen::sqlite::Store::new("org-store").fixtures()?;
    assert!(!fixtures.is_empty());
    for (fixture, n) in fixtures.iter().zip(1..) {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("store");
        fixture.restore(&path)?;
        let stored = SqliteOrgStore::open(&path)?.load()?;
        let org = stored.ok_or("nothing stored")?.restore(SERVER)?;
        far += becomes_a_model(&format!("store {n}"), &org)?;
    }
    assert!(far > 0, "none shows a pane of another host");
    Ok(())
}

#[test]
fn every_frozen_handoff_becomes_a_model() -> Outcome {
    let handoffs = phux_frozen::custom_json("upgrade-blob", |_| Ok(serde_json::Value::Null))
        .in_dir("tests/fixtures/upgrade-blob");
    let handoffs = handoffs.fixtures();
    assert!(handoffs.len() >= 8);
    for (name, bytes) in handoffs {
        let blob = StateBlob::from_bytes(&bytes)?.org;
        let org = Org::restore(
            blob.authority,
            SERVER,
            blob.sessions,
            blob.resources,
            blob.arrangements,
            [],
        )?;
        becomes_a_model(&name, &org)?;
    }
    Ok(())
}
