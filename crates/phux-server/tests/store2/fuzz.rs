//! Damage anywhere in the file.

use std::collections::BTreeMap;
use std::path::Path;

use phux_core::OperationId;
use phux_core::Stamp;
use phux_core::block::Op;
use phux_server::org_store::v2::Beside;
use phux_server::org_store::v2::Error;
use phux_server::org_store::v2::Store;

use crate::host::Host;
use crate::host::new_tab;
use crate::server::busy_and;
use crate::server::plain;
use crate::support::empty;
use crate::support::files;
use crate::support::stays_mended;
use crate::support::work;

/// Damage the file anywhere: it is refused, or put right and reported, or
/// changes nothing. Nothing in between.
#[test]
fn no_damage_goes_unnoticed() {
    let mut server = busy_and(false);
    let session = work(&server.host.model);
    for _ in 0..20 {
        server.block(plain(), new_tab(session));
    }
    let model = server.host.model.clone();
    let payloads: BTreeMap<_, _> = model
        .blocks()
        .map(|block| (block.key, server.store.payload(block.key).unwrap()))
        .collect();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    let clean = std::fs::read(&path).unwrap();
    let mut seed = 77_u64;
    let mut random = move |of: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed >> 1).unwrap() % of
    };
    // `STORE2_FLIPS` for a longer run by hand.
    let flips = std::env::var("STORE2_FLIPS").ok();
    let flips = flips.and_then(|flips| flips.parse().ok()).unwrap_or(60);
    let pages = clean.len() / 4096;
    let mut tally = BTreeMap::<_, usize>::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    let every = if flips > 1000 { 1 } else { 3 };
    for n in (0..flips).chain((flips..flips + pages + 30).step_by(every)) {
        for file in files(dir.path()).keys() {
            std::fs::remove_file(file).unwrap();
        }
        let mut bytes = clean.clone();
        let what = if n < flips {
            let (at, bit) = (random(clean.len()), random(8));
            bytes[at] ^= 1 << bit;
            format!("bit {bit} of {at}")
        } else if n < flips + pages {
            bytes[(n - flips) * 4096..][..4096].fill(0);
            format!("page {} zero", n - flips)
        } else {
            bytes.truncate(clean.len() * (n - flips - pages) / 30);
            format!("cut to {}", bytes.len())
        };
        if bytes == clean {
            continue;
        }
        std::fs::write(&path, &bytes).unwrap();
        let outcome = match Store::open(&path, now) {
            Err(Error::Missing(_)) => {
                assert!(bytes.is_empty(), "{what}");
                "empty"
            }
            Err(Error::NotOurs(_)) => "not ours",
            Err(Error::Damaged { .. }) => "refused",
            Err(Error::Sqlite(error)) => panic!("{what}: {error}"),
            Err(error) => panic!("{what}: {error:?}"),
            Ok(opened) if opened.mended => {
                assert!(!opened.unseen.is_empty(), "{what}");
                assert!(!stays_mended(opened, &path, now), "{what}");
                "mended"
            }
            Ok(opened) => {
                assert_eq!(opened.model, model, "{what}");
                for (block, payload) in &payloads {
                    assert_eq!(opened.store.payload(*block).unwrap(), *payload, "{what}");
                }
                "unharmed"
            }
        };
        if outcome != "empty" && outcome != "not ours" {
            let made = Store::create(&path, &empty(), now).unwrap_err();
            let kept = matches!(made, Error::Exists(_) | Error::Damaged { .. });
            assert!(kept, "{what}: {made:?}");
            still_takes_commits(&path, &what, now);
        }
        *tally.entry((n >= flips, outcome)).or_default() += 1;
    }
    println!("bits, then pages and cuts: {tally:?}");
    assert!(tally[&(false, "mended")] > 5, "{tally:?}");
}

/// A store that opens takes changes to its blocks, and has them later.
fn still_takes_commits(path: &Path, what: &str, now: Stamp) {
    let Ok(opened) = Store::open(path, now) else {
        return;
    };
    let mut host = Host::new();
    host.model = opened.model;
    host.now = now.0 + 1000;
    let mut store = opened.store;
    let mut seq = opened.journal_seq;
    let blocks: Vec<_> = host.model.blocks().map(|block| block.key).collect();
    for block in blocks.into_iter().step_by(6) {
        seq += 1;
        let operation = OperationId::from_bytes((u128::from(seq) << 64).to_be_bytes());
        let name = Some(format!("renamed {seq}"));
        let op = Op::BlockRename {
            block,
            name,
            apart: false,
        };
        let command = phux_core::block::Command { operation, op };
        let caller = crate::host::owner();
        let applied = host.send(&caller, &command).unwrap();
        let kept = store.commit(
            &applied.transition,
            &Beside::default(),
            seq,
            Stamp(host.now),
        );
        kept.unwrap_or_else(|error| panic!("{what}: {error:?}"));
    }
    drop(store);
    let again = Store::open(path, Stamp(host.now)).unwrap();
    assert_eq!(again.model, host.model, "{what}");
    assert!(!again.mended, "{what}: {:?}", again.unseen);
}
