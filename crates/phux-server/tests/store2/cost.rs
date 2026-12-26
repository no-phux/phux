//! What a commit costs follows what it changes, not what the host holds.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_core::block::{Axis, BlockKey, LayoutNode, Op, PlaceAt, Share, Side, Stack, TabKey};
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

/// Pages written for renaming a block, and for opening one beside it. How
/// long the fastest took is only printed.
fn cost(blocks: usize) -> [usize; 2] {
    let (host, block) = host_of(blocks);
    assert!(host.model.blocks().count() >= blocks);
    let mut server = Server::on(host);
    server.check = false;
    let mut measure = |what: &str, op: &dyn Fn(usize) -> Op| {
        let (mut most, mut least) = (0, usize::MAX);
        let mut fastest = Duration::MAX;
        for n in 0..15 {
            let applied = server.host.ok(op(n));
            let before = frames(&server.path());
            let start = Instant::now();
            server.commit(&applied.transition);
            fastest = fastest.min(start.elapsed());
            let wrote = written(&before, &frames(&server.path()));
            (most, least) = (most.max(wrote), least.min(wrote));
        }
        assert!(least > 0);
        println!("{what} at {blocks} blocks: {most} pages, {fastest:?}");
        most
    };
    let rename = measure("rename", &|n| Op::BlockRename {
        block,
        name: Some(format!("name {n}")),
        apart: false,
    });
    let opened = measure("open", &|_| open(plain(), beside(block, Side::Right)));
    [rename, opened]
}

#[test]
fn a_commit_at_5_000_blocks_writes_what_it_does_at_50() {
    let (small, large) = (cost(50), cost(5_000));
    for (what, (small, large)) in ["rename", "open"].iter().zip(small.iter().zip(&large)) {
        // Each tree a commit writes to may be a level or two deeper.
        assert!(large <= &(small * 2), "{what}: {small} pages, then {large}");
        assert!(*large < 40, "{what}: {large} pages");
    }
}

/// A commit that looked at every block would write no more and still take
/// longer with each. Here it can't look: once the store is open, every page
/// with only other blocks on it is made unreadable.
#[test]
fn a_commit_reads_no_block_it_does_not_change() {
    let (host, block) = host_of(5_000);
    let newest = host.model.blocks().last().unwrap().key;
    let mut server = Server::on(host);
    server.check = false;
    let path = server.path();
    let mut bytes = std::fs::read(&path).unwrap();
    let newest_row = newest.to_string();
    let row = block.to_string();
    let mut gone = 0;
    for page in bytes.as_chunks_mut::<4096>().0.iter_mut().skip(1) {
        let has = |text: &str| page.windows(text.len()).any(|at| at == text.as_bytes());
        // Where a new row goes is found from the last one.
        if has("\"made_by\"") && !has(&row) && !has(&newest_row) {
            page.fill(0);
            gone += 1;
        }
    }
    assert!(gone > 1_000, "{gone} pages");
    std::fs::write(&path, bytes).unwrap();
    for op in [
        Op::BlockRename {
            block,
            name: Some("renamed".to_owned()),
            apart: false,
        },
        open(plain(), beside(block, Side::Right)),
    ] {
        let applied = server.host.ok(op);
        // It fails here if it reads one of them.
        server.commit(&applied.transition);
    }
    let all = "SELECT SUM(LENGTH(record)) FROM blocks";
    let read = crate::support::raw(&path).query_row(all, [], |row| row.get::<_, i64>(0));
    assert!(read.is_err(), "they can still be read: this shows nothing");
}

/// One tab of `blocks` blocks side by side, or in stacks when that is deeper
/// than a tab may be.
fn one_tab_of(blocks: usize) -> (Host, BlockKey) {
    let mut host = Host::new();
    let work = host.session("s", SessionLifetime::Persistent, Vec::new());
    let first = host.block(new_tab(work));
    let mut rows = host.model.clone().into_rows();
    let pattern = rows.blocks[0].clone();
    let mut leaves = Vec::new();
    let mut keys = vec![first];
    for n in 1..u32::try_from(blocks).unwrap() {
        let mut block = pattern.clone();
        let mut key = [0x77; 16];
        let mixed = u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        key[..8].copy_from_slice(&mixed.to_be_bytes());
        block.key = BlockKey::from_bytes(key);
        block.alias.0 += 1_000 + n;
        keys.push(block.key);
        rows.blocks.push(block);
    }
    for stack in keys.chunks(blocks.div_ceil(100)) {
        let stack = Stack::new(stack.to_vec(), 0).unwrap();
        leaves.push(LayoutNode::Leaf(stack));
    }
    while leaves.len() > 1 {
        let mut pairs = leaves.into_iter();
        let mut wider = Vec::new();
        while let Some(left) = pairs.next() {
            wider.push(match pairs.next() {
                Some(right) => LayoutNode::split(Axis::Row, Share::HALF, left, right),
                None => left,
            });
        }
        leaves = wider;
    }
    rows.next_alias.0 += 100_000;
    rows.tabs[0].layout = leaves.pop().unwrap();
    host.model = phux_core::block::Model::load(rows).unwrap();
    (host, first)
}

/// A tab is one row with its whole layout, written again by whatever changes
/// it.
#[test]
fn a_tab_of_100_blocks_costs_little_more_than_a_small_one() {
    let mut pages = Vec::new();
    for blocks in [5, 100, 5_000] {
        let (host, block) = one_tab_of(blocks);
        let mut server = Server::on(host);
        server.check = false;
        let sql = "SELECT LENGTH(record) FROM tabs";
        let bytes: i64 = crate::support::raw(&server.path())
            .query_row(sql, [], |row| row.get(0))
            .unwrap();
        let (mut most, mut least) = (0, u128::MAX);
        for _ in 0..15 {
            let at = PlaceAt::Stack { with: block };
            let applied = server.host.ok(open(plain(), at));
            let before = frames(&server.path());
            let start = Instant::now();
            server.commit(&applied.transition);
            least = least.min(start.elapsed().as_micros());
            most = most.max(written(&before, &frames(&server.path())));
        }
        println!("open in a tab of {blocks}: {bytes} bytes, {most} pages, {least} us");
        pages.push(most);
    }
    assert!(pages[1] <= pages[0] + 6, "{pages:?}");
}

/// Everything is read and checked when a server starts. How long that takes
/// is only printed.
#[test]
fn a_store_of_5_000_blocks_opens_whole() {
    let (host, _) = host_of(5_000);
    let model = host.model.clone();
    let server = Server::on(host);
    let path = server.path();
    let (_dir, _, now) = server.stop();
    let mut least = u128::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        let opened = phux_server::org_store::v2::Store::open(&path, now).unwrap();
        least = least.min(start.elapsed().as_millis());
        assert_eq!(opened.model, model);
    }
    let size = std::fs::metadata(&path).unwrap().len();
    println!("opening 5,000 blocks, {size} bytes: {least} ms");
}
