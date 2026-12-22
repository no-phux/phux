//! The cost of one change must not grow with the session.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use phux_client_core::blocks::{
    At, BlockRead, Change, Live, Own, Read, SessionView, Step, Update, rows,
};
use phux_core::block::{BlockKey, Side, TabKey};

use crate::cards::says;
use crate::host::{Host, SHELL, at};

/// A session of `blocks` in tabs of ten.
fn large(blocks: usize) -> Read {
    let (mut host, session, first) = Host::with_shell();
    let mut last = first;
    for n in 1..10 {
        let side = if n % 2 == 0 { Side::Right } else { Side::Below };
        last = host.open(SHELL, at(last, side));
    }
    let mut read = host.read(session).unwrap();
    let (tab, rows) = (read.tabs.remove(0), std::mem::take(&mut read.blocks));
    read.session.tabs.clear();
    let key = |n: usize, block: BlockKey| {
        let mut bytes = *block.as_bytes();
        bytes[..4].copy_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
        BlockKey::from_bytes(bytes)
    };
    for n in 0..blocks / 10 {
        let mut tab = tab.clone();
        tab.key = TabKey::from_bytes(*key(n, last).as_bytes());
        let leaves = tab
            .layout
            .filter_map(&mut |stack| Some(key(n, stack.blocks()[0]).into()));
        tab.layout = leaves.unwrap();
        read.session.tabs.push(tab.key);
        read.tabs.push(tab);
        read.blocks.extend(rows.iter().map(|row| {
            let mut block = row.block.clone();
            block.key = key(n, block.key);
            let live = Live::default();
            BlockRead { block, live }
        }));
    }
    read
}

/// The quickest of a few runs of `rounds` changes, and what they were.
fn measure(blocks: usize, rounds: u64) -> [(&'static str, Duration); 4] {
    let read = large(blocks);
    let mut best = ["status", "rename", "divider", "keyboard"].map(|name| (name, Duration::MAX));
    let keys: Vec<_> = read.blocks.iter().map(|row| row.block.clone()).collect();
    for _ in 0..5 {
        let mut view = SessionView::new(read.clone());
        let mut own = Own::new(Some(1));
        own.settle(&view);
        let server = view.server();
        let mut time = |which: usize, run: &mut dyn FnMut(u64, &mut SessionView, &mut Own)| {
            let start = Instant::now();
            for round in 0..rounds {
                run(round, &mut view, &mut own);
            }
            best[which].1 = best[which].1.min(start.elapsed());
        };
        let nth = |round: u64| &keys[usize::try_from(round).unwrap() * 7919 % keys.len()];
        let send = |view: &mut SessionView, at, change| {
            let changes = vec![change];
            let update = Update {
                server,
                at,
                changes,
            };
            assert_eq!(view.apply(update), Step::Done);
        };
        time(0, &mut |round, view, _| {
            let change = Change::Status(nth(round).key, Some(says("x")));
            send(view, At::Live(view.live() + 1), change);
        });
        time(1, &mut |round, view, own| {
            let mut block = nth(round).clone();
            block.name = Some("x".to_owned());
            send(
                view,
                At::View(view.view() + 1),
                Change::Block(Box::new(block)),
            );
            own.settle(view);
        });
        time(2, &mut |round, view, own| {
            let tab = view.tab_of(nth(round).key).unwrap();
            let mut tab = view.tab(tab).unwrap().clone();
            tab.name = Some(round.to_string());
            send(view, At::View(view.view() + 1), Change::Tab(Box::new(tab)));
            own.settle(view);
            assert!(own.screen(view).is_some());
        });
        time(3, &mut |_, view, own| {
            let to = own
                .look(view, Side::Below)
                .or_else(|| own.look(view, Side::Above));
            assert!(own.focus(view, to.unwrap()));
        });
    }
    best
}

#[test]
fn a_change_costs_the_same_in_a_large_session() {
    let (small, large) = (measure(500, 500), measure(5000, 500));
    for ((name, small), (_, large)) in small.into_iter().zip(large) {
        // Ten times as many blocks. Looking at each would take ten times as
        // long; finding one takes a few steps more.
        assert!(
            large < small * 5,
            "{name}: {small:?} with 500, {large:?} with 5000"
        );
    }
}

/// `cargo test --release -p phux-client-core --test blocks -- --ignored --nocapture`
#[test]
#[ignore = "prints times"]
fn times_at_5000_blocks() {
    let rounds = 2000;
    let mut out = String::new();
    for size in [500, 5000] {
        for (name, took) in measure(size, rounds) {
            let each = took.as_nanos() / u128::from(rounds);
            writeln!(out, "{size} blocks, {name}: {each} ns").unwrap();
        }
        let read = large(size);
        let start = Instant::now();
        let view = SessionView::new(read);
        let loaded = start.elapsed();
        let start = Instant::now();
        let listed = rows(&view).len();
        assert_eq!(listed, size);
        let all = start.elapsed();
        writeln!(out, "{size} blocks, read: {loaded:?}, rows: {all:?}").unwrap();
    }
    panic!("{out}");
}
