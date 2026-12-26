//! What is no longer shared leaves its name nowhere but in backups.

use phux_core::block::{Caller, Op, Withdrawn};
use phux_server::org_store::v2::Store;

use crate::host::{Host, new_tab};
use crate::server::{Server, beside_of, outside};
use crate::support::{files, raw, work};

const SECRET: &str = "Alice's \"taxes\" 4711";

/// The part of it no spelling changes.
const NEEDLE: &[u8] = b"taxes";

/// The files that hold the name, those under `backups/` or the others.
fn found(server: &std::path::Path, backups: bool) -> Vec<String> {
    let all = files(server).into_iter().filter(|(path, bytes)| {
        let is_backup = path.to_str().unwrap().contains("/backups/");
        is_backup == backups && bytes.windows(NEEDLE.len()).any(|bytes| bytes == NEEDLE)
    });
    all.map(|(path, _)| path.display().to_string()).collect()
}

#[test]
fn a_private_name_is_found_nowhere_but_in_backups() {
    let mut server = Server::new();
    server.check = false; // which would copy it
    let session = server.session("work", phux_core::SessionLifetime::Persistent);
    let block = server.announce(outside("talk"), new_tab(session));
    let name = Some(SECRET.to_owned());
    server.ok(Op::BlockRename {
        block,
        name,
        apart: false,
    });
    let backup = server.store.snapshot("before").unwrap();
    let path = server.path();
    let (dir, _, now) = server.stop();
    // Its record and a receipt that names it are damaged, so that both are
    // set aside with the name in them.
    let db = raw(&path);
    for damage in [
        "UPDATE blocks SET record = substr(record, 1, length(record) - 1)",
        "UPDATE receipts SET receipt = receipt || '}' WHERE receipt LIKE '%taxes%'",
        "UPDATE sessions SET record = '{' WHERE name = 'work'",
    ] {
        assert_eq!(db.execute(damage, []).unwrap(), 1, "{damage}");
    }
    drop(db);
    let opened = Store::open(&path, now).unwrap();
    assert_eq!(opened.unseen.len(), 3);
    assert!(!found(dir.path(), false).is_empty(), "nothing to forget");

    let mut host = Host::new();
    host.model = opened.model;
    host.now = now.0 + 1000;
    let mut store = opened.store;
    let why = Withdrawn::NotShared;
    let caller = Caller::server();
    let command = phux_core::block::Command {
        operation: phux_core::OperationId::from_bytes([9; 16]),
        op: Op::Withdraw { block, why },
    };
    let gone = host.send(&caller, &command).unwrap();
    let mut beside = beside_of(&gone.transition);
    beside.forget.insert(block, Some(SECRET.to_owned()));
    let seq = opened.journal_seq + 1;
    store
        .commit(&gone.transition, &beside, seq, phux_core::Stamp(host.now))
        .unwrap();
    // While it is open, so the write-ahead file counts too.
    assert_eq!(found(dir.path(), false), Vec::<String>::new());
    assert_eq!(found(dir.path(), true), [backup.display().to_string()]);
    // What was set aside about anything else is still whole.
    let aside = store.set_aside().unwrap();
    assert_eq!(aside.len(), 3);
    let left: Vec<_> = aside.iter().filter(|row| !row.record.is_empty()).collect();
    assert_eq!(left.len(), 1);
    assert_eq!(
        (left[0].table.as_str(), left[0].record.as_slice()),
        ("sessions", &b"{"[..])
    );
    let model = host.model.clone();
    assert!(model.session(work(&model)).is_some());
    drop(store);
    assert_eq!(found(dir.path(), false), Vec::<String>::new());
    assert!(!Store::open(&path, now).unwrap().mended);
}
