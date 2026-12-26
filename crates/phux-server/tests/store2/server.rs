//! Core's test host with a store under it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use bytes::Bytes;
use phux_core::block::{
    Applied, BlockKey, Caller, CloseTarget, CreatorGeneration, Delta, FORGET_IDS_AFTER_MS, Model,
    NewBlock, OnEnd, Op, Opaque, Outcome, PlaceAt, Refusal, Side, Transition, Withdrawn, YOUNG_MS,
};
use phux_core::{OperationId, ProcIdentity, SessionKey, SessionLifetime, Stamp};
use phux_server::org_store::v2::{
    Beside, Opened, RECEIPT_CAP, RECEIPT_HORIZON_MS, Registration, Seed, Store,
};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

use crate::host::{
    Host, LOCAL, OUTSIDE, OUTSIDE_FACTS, announced, beside, close, creator, detached, new_block,
    new_tab, open, owner,
};
use crate::support::{FAR, crashed};

/// Not text, as nothing says they are.
pub const OPTIONS: &[u8] = b"\xff\x00options";
pub const NEWER: &[u8] = b"\xfe\x00newer options";
pub const SAVED: &[u8] = b"\xfd\x00saved";

pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn opaque(bytes: &'static [u8]) -> Opaque {
    Opaque {
        format: "acme.format/1".into(),
        bytes: Bytes::from_static(bytes),
    }
}

/// The bytes a transition needs beside it.
pub fn beside_of(transition: &Transition) -> Beside {
    let find = |wanted: &[u8; 32]| {
        let all = [OPTIONS, NEWER, SAVED];
        opaque(all.into_iter().find(|b| digest(b) == *wanted).unwrap())
    };
    let mut beside = Beside::default();
    for delta in &transition.deltas {
        match delta {
            Delta::PutOptions(block, digest) => {
                beside.options.insert(*block, find(digest));
            }
            Delta::PutSaved(block, digest) => {
                beside.saved.insert(*block, find(digest));
            }
            _ => {}
        }
    }
    beside
}

pub fn plain() -> NewBlock {
    NewBlock {
        options_digest: digest(OPTIONS),
        on_end: OnEnd::Keep,
        ..new_block(LOCAL)
    }
}

pub fn outside(id: &str) -> NewBlock {
    NewBlock {
        options_digest: digest(OPTIONS),
        name: Some("a conversation".to_owned()),
        ..announced(id)
    }
}

pub struct Server {
    pub host: Host,
    pub store: Store,
    pub dir: TempDir,
    /// Every kind of write a request made so far.
    pub wrote: BTreeSet<String>,
    /// The bytes each block should have.
    pub payloads: BTreeMap<BlockKey, [Option<&'static [u8]>; 2]>,
    /// What each commit was, in order.
    pub done: Vec<Transition>,
    /// Compare the store with the host after every commit.
    pub check: bool,
}

impl Server {
    pub fn new() -> Self {
        Self::on(Host::new())
    }

    pub fn on(host: Host) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let seed = Seed::new(host.model.clone().into_rows());
        let path = dir.path().join("v2.sqlite3");
        let mut store = Store::create(&path, &seed, Stamp(1)).unwrap();
        for creator in host.creators.keys() {
            let asked = Registration {
                creator,
                declaration: "{}",
                proof_hash: [0; 32],
                held: &BTreeSet::new(),
            };
            // The host's creators are at their third.
            for _ in 0..3 {
                store.register(&asked, Stamp(1)).unwrap();
            }
        }
        Self {
            host,
            store,
            dir,
            wrote: BTreeSet::new(),
            payloads: BTreeMap::new(),
            done: Vec::new(),
            check: true,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("v2.sqlite3")
    }

    pub const fn now(&self) -> Stamp {
        Stamp(self.host.now)
    }

    pub fn try_as(&mut self, caller: &Caller, op: Op) -> Result<Applied, Refusal> {
        let applied = self.host.try_as(caller, op)?;
        self.commit(&applied.transition);
        Ok(applied)
    }

    pub fn commit(&mut self, transition: &Transition) {
        let beside = beside_of(transition);
        self.done.push(transition.clone());
        let seq = u64::try_from(self.done.len()).unwrap();
        let now = self.now();
        self.store.commit(transition, &beside, seq, now).unwrap();
        for delta in &transition.deltas {
            let name = format!("{delta:?}");
            self.wrote
                .insert(name.split('(').next().unwrap().to_owned());
            self.expect(delta);
        }
        if self.check {
            self.assert_kept();
        }
    }

    fn expect(&mut self, delta: &Delta) {
        let bytes = |wanted: &[u8; 32]| {
            let all = [OPTIONS, NEWER, SAVED];
            all.into_iter().find(|b| digest(b) == *wanted)
        };
        match delta {
            Delta::PutOptions(block, digest) => {
                self.payloads.entry(*block).or_default()[0] = bytes(digest);
            }
            Delta::PutSaved(block, digest) => {
                self.payloads.entry(*block).or_default()[1] = bytes(digest);
            }
            Delta::DropSaved(block) => {
                if let Some(payload) = self.payloads.get_mut(block) {
                    payload[1] = None;
                }
            }
            Delta::DropBlock(block) => {
                self.payloads.remove(block);
            }
            _ => {}
        }
    }

    /// Memory forgets the receipts the store forgets.
    pub fn prune(&mut self, before: Stamp) -> Vec<OperationId> {
        let young = Stamp(self.host.now.saturating_sub(YOUNG_MS));
        self.host.model.prune_receipts(before, RECEIPT_CAP, young)
    }

    /// A crash right now leaves exactly what the host holds.
    pub fn assert_kept(&self) {
        let opened = self.after_crash();
        assert!(!opened.mended, "{:?}", opened.store.set_aside());
        assert_eq!(opened.model, self.host.model);
        assert_eq!(opened.journal_seq, u64::try_from(self.done.len()).unwrap());
        for (block, [options, saved]) in &self.payloads {
            let payload = opened.store.payload(*block).unwrap().unwrap();
            assert_eq!(Some(&payload.options.bytes[..]), *options);
            assert_eq!(
                payload.saved.map(|saved| saved.bytes.to_vec()),
                saved.map(<[u8]>::to_vec)
            );
        }
    }

    pub fn after_crash(&self) -> Opened {
        let copy = crashed(&self.path(), &self.dir.path().join("crashed"));
        Store::open(&copy, self.now()).unwrap()
    }

    pub fn ok(&mut self, op: Op) -> Applied {
        self.try_as(&owner(), op).unwrap()
    }

    pub fn report(&mut self, op: Op) -> Applied {
        self.try_as(&Caller::server(), op).unwrap()
    }

    pub fn session(&mut self, name: &str, lifetime: SessionLifetime) -> SessionKey {
        let made = self.ok(Op::SessionCreate {
            name: name.to_owned(),
            lifetime,
            attrs: phux_core::Attrs::default(),
            tabs: Vec::new(),
        });
        made.reply.session.unwrap()
    }

    /// A running block of the local creator.
    pub fn block(&mut self, new: NewBlock, at: PlaceAt) -> BlockKey {
        let block = self.ok(open(new, at)).reply.blocks[0].block;
        self.report(Op::RunStarted {
            block,
            run: self.host.run(block),
            generation: CreatorGeneration(3),
            proc: Some(ProcIdentity {
                pid: 4242,
                pgid: 4242,
                start_raw: 1,
                boot_id: [7; 16],
            }),
        });
        block
    }

    pub fn announce(&mut self, new: NewBlock, at: PlaceAt) -> BlockKey {
        let facts = std::mem::replace(&mut self.host.facts, OUTSIDE_FACTS);
        let made = self.try_as(&creator(OUTSIDE, 3), open(new, at)).unwrap();
        self.host.facts = facts;
        made.reply.blocks[0].block
    }

    pub fn end(&mut self, block: BlockKey, outcome: Outcome) {
        let run = self.host.run(block);
        self.report(Op::RunEnded {
            block,
            run,
            outcome,
            why: None,
        });
    }

    /// Close the store and return where it is, keeping its directory.
    pub fn stop(self) -> (TempDir, Model, Stamp) {
        let now = self.now();
        drop(self.store);
        (self.dir, self.host.model, now)
    }
}

/// A host on which every kind of write has happened, and one of every kind
/// of record is left.
pub fn busy() -> Server {
    busy_and(true)
}

/// The same one, compared with its store after every commit or not.
pub fn busy_and(check: bool) -> Server {
    let mut server = Server::new();
    server.check = check;
    let s = &mut server;
    let work = s.session("work", SessionLifetime::Persistent);
    let short = s.session("short", SessionLifetime::Persistent);
    let a = s.block(plain(), new_tab(work));
    let b = s.block(plain(), beside(a, Side::Right));
    let c = s.block(plain(), PlaceAt::Stack { with: b });
    let bound = NewBlock {
        bound_to: Some(a),
        ..plain()
    };
    s.block(bound, detached(work));

    // A run that is kept, then replaced.
    let run = s.host.run(c);
    for saved in [Some(SAVED), None, Some(SAVED)] {
        s.report(Op::RunSaved {
            block: c,
            run,
            digest: saved.map(digest),
        });
    }
    s.end(c, Outcome::Signaled { signal: 9 });
    let expected = s.host.model.block(c).unwrap().revision;
    s.ok(Op::RunAgain {
        block: c,
        expected,
        options_digest: Some(digest(NEWER)),
    });

    // A session that ends with its last block, whose program ends later.
    let last = s.block(plain(), new_tab(short));
    s.ok(Op::SessionSetLifetime {
        session: short,
        lifetime: SessionLifetime::Ephemeral,
    });
    let run = s.host.run(last);
    s.ok(close(CloseTarget::Block(last), 0));
    let outcome = Outcome::Unobserved;
    s.report(Op::RunEnded {
        block: last,
        run,
        outcome,
        why: None,
    });
    let going = s.block(plain(), new_tab(work));
    s.ok(close(CloseTarget::Block(going), 0));

    // Conversations: one is taken back and comes again, one a person closed.
    // The first one's name is also in the receipt of the person who chose it.
    let talk = s.announce(outside("talk 1"), new_tab(work));
    s.ok(Op::BlockRename {
        block: talk,
        name: Some("private".to_owned()),
        apart: None,
    });
    s.try_as(
        &creator(OUTSIDE, 3),
        Op::Withdraw {
            block: talk,
            why: Withdrawn::NotShared,
        },
    )
    .unwrap();
    s.announce(outside("talk 1"), new_tab(work));
    let shut = s.announce(outside("talk 2"), new_tab(work));
    s.ok(close(CloseTarget::Block(shut), 0));

    // Two blocks elsewhere: one close is confirmed and one is owed.
    for (n, told) in [(0xb1, true), (0xb2, false)] {
        let key = BlockKey::from_bytes([n; 16]);
        let far = NewBlock {
            key: Some(key),
            ..plain()
        };
        s.ok(Op::Open {
            block: Box::new(far),
            at: new_tab(work),
            on: Some(FAR),
        });
        s.ok(close(CloseTarget::Block(key), 0));
        let owed = s.host.model.owed().find(|owed| owed.block == key);
        let close = owed.unwrap().close;
        if told {
            s.report(Op::OwedSettled {
                host: FAR,
                block: key,
                close,
            });
        }
    }

    // One close is undone, and one can still be.
    s.ok(close(CloseTarget::Block(b), 5000));
    s.ok(Op::UndoClose { close: None });
    s.ok(close(CloseTarget::Block(a), 60_000));
    server
}

/// One that left so long ago that its id is forgotten. It is no part of
/// [`busy`], whose clock hardly moves.
pub fn forget_one(server: &mut Server) {
    let session = server.session("then", SessionLifetime::Persistent);
    let old = server.announce(outside("talk 0"), detached(session));
    let why = Withdrawn::Archived;
    let withdraw = Op::Withdraw { block: old, why };
    server.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
    server.host.now += FORGET_IDS_AFTER_MS;
    // The store prunes old receipts as it commits, and the host when told.
    let check = std::mem::replace(&mut server.check, false);
    server.report(Op::ForgetIds { at_most: 9 });
    let before = Stamp(server.host.now - RECEIPT_HORIZON_MS);
    server.prune(before);
    server.check = check;
    server.assert_kept();
}

/// Every kind of write there is.
pub const EVERY_WRITE: [&str; 21] = [
    "DropBlock",
    "DropClose",
    "DropExternal",
    "DropOwed",
    "DropSaved",
    "DropSession",
    "DropStop",
    "DropTab",
    "DropTombstone",
    "NextAlias",
    "PastRun",
    "PutBlock",
    "PutClose",
    "PutExternal",
    "PutOptions",
    "PutOwed",
    "PutReceipt",
    "PutSaved",
    "PutSession",
    "PutStop",
    "PutTab",
];
