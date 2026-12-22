//! What a commit costs follows what it changes, not what the host holds.

use std::path::Path;
use std::time::Instant;

use phux_core::block::{BlockKey, Op, Side, TabKey};
use phux_core::{SessionKey, SessionLifetime};

use crate::host::{Host, beside, new_block, new_tab, open};
use crate::server::{Server, plain};

const FRAME: usize = 4096 + 24;

/// A host of `blocks` blocks, five to a tab and 25 to a session, all of them
/// running.
fn host_of(blocks: usize) -> (Host, BlockKey) {
    let mut host = Host::new();
    let mut last = None;
    let mut rows = {
        let work = host.session("s 0", SessionLifetime::Persistent, Vec::new());
        for n in 0..25 {
            let at = match last {
                Some(last) if n % 5 != 0 => beside(last, Side::Right),
                _ => new_tab(work),
            };
            last = Some(host.block(at));
        }
        host.open(new_block(crate::host::LOCAL), new_tab(work));
        host.model.clone().into_rows()
    };
    // Copies of that session, under other keys: making 5,000 one by one
    // checks the whole host each time.
    let text = |rows: &phux_core::block::Rows| {
        let own: Vec<_> = rows.sessions.iter().filter(|s| s.name == "s 0").collect();
        serde_json::to_string(&(own, &rows.tabs, &rows.blocks)).unwrap()
    };
    let pattern = text(&rows);
    // The text of each key, and what it is in a copy.
    let copied = |mut key: [u8; 16], copy: u32| {
        key[..4].copy_from_slice(&copy.to_be_bytes());
        key
    };
    let renamed = |copy: u32| {
        let mut keys = Vec::new();
        for block in &rows.blocks {
            let new = BlockKey::from_bytes(copied(*block.key.as_bytes(), copy));
            keys.push((block.key.to_string(), new.to_string()));
        }
        for tab in &rows.tabs {
            let new = TabKey::from_bytes(copied(*tab.key.as_bytes(), copy));
            keys.push((tab.key.to_string(), new.to_string()));
        }
        for session in rows.sessions.iter().filter(|s| s.name == "s 0") {
            let new = SessionKey::from_bytes(copied(*session.key.as_bytes(), copy));
            keys.push((session.key.to_string(), new.to_string()));
        }
        keys
    };
    let per = rows.blocks.len();
    let sessions = u32::try_from(blocks.div_ceil(per)).unwrap();
    let renamed: Vec<_> = (1..sessions).map(|copy| (copy, renamed(copy))).collect();
    for (copy, keys) in renamed {
        let mut text = pattern.replace("\"s 0\"", &format!("\"s {copy}\""));
        for (key, new) in &keys {
            text = text.replace(key.as_str(), new);
        }
        let (sessions, tabs, mut made): (
            Vec<phux_core::block::Session>,
            Vec<phux_core::block::Tab>,
            Vec<phux_core::block::Block>,
        ) = serde_json::from_str(&text).unwrap();
        for block in &mut made {
            block.alias.0 += copy * 100;
        }
        rows.sessions.extend(sessions);
        rows.tabs.extend(tabs);
        rows.blocks.extend(made);
    }
    rows.next_alias.0 += u32::try_from(blocks * 100).unwrap();
    host.model = phux_core::block::Model::load(rows).unwrap();
    (host, last.unwrap())
}

/// The frames of the write-ahead file. One written again never repeats: its
/// header has a number that changes each time SQLite starts the file over.
fn frames(path: &Path) -> Vec<Vec<u8>> {
    let wal = std::fs::read(path.with_file_name("v2.sqlite3-wal")).unwrap();
    wal[32..].chunks(FRAME).map(<[u8]>::to_vec).collect()
}

fn written(before: &[Vec<u8>], after: &[Vec<u8>]) -> usize {
    let is_new = |(n, frame): &(usize, &Vec<u8>)| before.get(*n) != Some(*frame);
    after.iter().enumerate().filter(is_new).count()
}

/// Pages written and the fewest microseconds for renaming a block, and for
/// opening one beside it.
fn cost(blocks: usize) -> [(usize, u128); 2] {
    let (host, block) = host_of(blocks);
    assert!(host.model.blocks().count() >= blocks);
    let mut server = Server::on(host);
    server.check = false;
    let mut measure = |op: &dyn Fn(usize) -> Op| {
        let (mut most, mut least) = (0, usize::MAX);
        let mut times = Vec::new();
        for n in 0..15 {
            let applied = server.host.ok(op(n));
            let before = frames(&server.path());
            let start = Instant::now();
            server.commit(&applied.transition);
            times.push(start.elapsed().as_micros());
            let wrote = written(&before, &frames(&server.path()));
            (most, least) = (most.max(wrote), least.min(wrote));
        }
        assert!(least > 0);
        (most, times.into_iter().min().unwrap())
    };
    let rename = measure(&|n| Op::BlockRename {
        block,
        name: Some(format!("name {n}")),
    });
    let opened = measure(&|_| open(plain(), beside(block, Side::Right)));
    [rename, opened]
}

#[test]
fn a_commit_at_5_000_blocks_writes_what_it_does_at_50() {
    let (small, large) = (cost(50), cost(5_000));
    println!("pages and fewest us at 50: {small:?}, at 5,000: {large:?}");
    for (what, (small, large)) in ["rename", "open"].iter().zip(small.iter().zip(&large)) {
        // Reading what did not change writes nothing and takes time. The
        // fastest of several says little about how busy the machine is.
        assert!(
            large.1 <= small.1 * 4,
            "{what}: {} us, then {}",
            small.1,
            large.1
        );
        // Each tree a commit writes to may be a level or two deeper.
        assert!(
            large.0 <= small.0 * 2,
            "{what}: {} pages, then {}",
            small.0,
            large.0
        );
        assert!(large.0 < 40, "{what}: {} pages", large.0);
    }
}
