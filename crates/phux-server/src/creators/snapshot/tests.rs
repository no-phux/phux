use std::error::Error;

use phux_core::InstanceId;
use phux_core::block::RunId;
use phux_resource::creator::{MAX_SNAPSHOT_BYTES, NewSnapshot, Tag};

use super::*;

const BEGAN: InstanceId = InstanceId::from_bytes([7; 16]);

type Checked<T = ()> = Result<T, Box<dyn Error>>;

fn value(body: impl Into<phux_resource::creator::Body>) -> Checked<NewSnapshot> {
    Ok(NewSnapshot {
        format: Tag::new("json")?,
        size: None,
        body: body.into(),
    })
}

fn snapshot() -> Snapshot {
    Snapshot::new(RunId::FIRST, BEGAN)
}

#[test]
fn a_slow_viewer_gets_the_newest_and_each_value_once() -> Checked {
    let formats = [Tag::new("json")?];
    let mut snapshot = snapshot();
    assert_eq!(snapshot.newer(None), None);
    snapshot.set(value("one")?, &formats)?;
    let (first, seen) = snapshot.newer(None).ok_or("none")?;
    assert_eq!(&first.value.body[..], b"one");
    assert_eq!(snapshot.newer(Some(seen)), None);
    for body in ["two", "three", "three"] {
        snapshot.set(value(body)?, &formats)?;
    }
    let (newest, now) = snapshot.newer(Some(seen)).ok_or("none")?;
    assert_eq!((&newest.value.body[..], newest.version), (&b"three"[..], 4));
    assert_eq!(snapshot.newer(Some(now)), None);

    // After an upgrade it has nothing to read again, and versions go on.
    let mut next = Snapshot::from_kept(RunId::FIRST, BEGAN, snapshot.value().cloned());
    assert_eq!(next.newer(Some(now)), None);
    assert_eq!(next.set(value("four")?, &formats), Ok(5));
    Ok(())
}

/// The same version of another run, or from before a cold start, is another
/// value.
#[test]
fn what_was_seen_elsewhere_does_not_count_here() -> Checked {
    let formats = [Tag::new("json")?];
    let mut snapshot = snapshot();
    snapshot.set(value("one")?, &formats)?;
    let seen = snapshot.newer(None).ok_or("none")?.1;
    for other in [
        Snapshot::new(RunId::FIRST.next(), BEGAN),
        Snapshot::new(RunId::FIRST, InstanceId::from_bytes([8; 16])),
    ] {
        let mut other = other;
        assert_eq!(other.newer(Some(seen)), None, "there is none yet");
        other.set(value("else")?, &formats)?;
        assert!(other.newer(Some(seen)).is_some(), "{other:?}");
    }
    Ok(())
}

#[test]
fn a_refused_value_leaves_the_one_there_was() -> Checked {
    let formats = [Tag::new("json")?, Tag::new("png")?];
    let mut snapshot = snapshot();
    snapshot.set(value(vec![0; MAX_SNAPSHOT_BYTES])?, &formats)?;
    let before = snapshot.clone();
    let large = snapshot.set(value(vec![0; MAX_SNAPSHOT_BYTES + 1])?, &formats);
    let unknown = snapshot.set(value("x")?, &formats[1..]);
    assert!(large.is_err() && unknown.is_err());
    assert_eq!(snapshot, before);
    Ok(())
}
