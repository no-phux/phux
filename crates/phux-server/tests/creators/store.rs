//! The 2.0 store as the registry's storage, and a way to make it fail.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use phux_core::Stamp;
use phux_core::block::{BlockKey, CreatorGeneration, CreatorName, Payload, Transition};
use phux_server::creators::{Beside, Homes, Keep, Lines, ProofHash};
use phux_server::org_store::v2::{self, Registration, Store};

pub struct Stored {
    pub store: Store,
    pub seq: u64,
    /// Writes that still work, when they are counted.
    pub works: Rc<Cell<Option<u32>>>,
    /// How many transitions were stored.
    pub commits: Rc<Cell<u64>>,
}

impl Stored {
    fn write(&self) -> Result<(), String> {
        match self.works.get() {
            Some(0) => return Err("the disk is full".to_owned()),
            Some(left) => self.works.set(Some(left - 1)),
            None => {}
        }
        Ok(())
    }
}

impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stored")
    }
}

impl Keep for Stored {
    type Error = String;

    fn register(
        &mut self,
        creator: &CreatorName,
        declaration: &str,
        proof_hash: ProofHash,
        held: &BTreeSet<ProofHash>,
        now: Stamp,
    ) -> Result<CreatorGeneration, String> {
        self.write()?;
        let asked = Registration {
            creator,
            declaration,
            proof_hash,
            held,
        };
        self.store.register(&asked, now).map_err(|e| e.to_string())
    }

    fn knows_proof(&self, creator: &CreatorName, hash: &ProofHash) -> Result<bool, String> {
        let known = self.store.registrations(creator);
        let known = known.map_err(|e| e.to_string())?;
        Ok(known.values().any(|known| known == hash))
    }

    fn homes(&self) -> Result<Homes, String> {
        let homes = self.store.homes().map_err(|e| e.to_string())?;
        let homes = homes.into_iter();
        Ok(homes
            .map(|(run, [began, last])| (run, Lines { began, last }))
            .collect())
    }

    fn cancel_proofs(&mut self, creator: &CreatorName) -> Result<(), String> {
        self.write()?;
        self.store.cancel_proofs(creator).map_err(|e| e.to_string())
    }

    fn commit(
        &mut self,
        transition: &Transition,
        beside: &Beside,
        now: Stamp,
    ) -> Result<(), String> {
        self.write()?;
        let beside = v2::Beside {
            options: beside.options.clone(),
            saved: beside.saved.clone(),
            forget: beside.forget.clone(),
            homes: beside
                .homes
                .iter()
                .map(|(run, lines)| (*run, [lines.began, lines.last]))
                .collect(),
        };
        let next = self.seq + 1;
        let kept = self.store.commit(transition, &beside, next, now);
        kept.map_err(|e| e.to_string())?;
        self.seq = next;
        self.commits.set(self.commits.get() + 1);
        Ok(())
    }

    fn payload(&self, block: BlockKey) -> Result<Option<Payload>, String> {
        self.store.payload(block).map_err(|e| e.to_string())
    }

    fn saved_bytes(&self) -> Result<BTreeMap<BlockKey, u64>, String> {
        self.store.saved_bytes().map_err(|e| e.to_string())
    }

    fn known_creators(&self) -> Result<Vec<(CreatorName, Option<String>)>, String> {
        let known = self.store.creators().map_err(|e| e.to_string())?;
        Ok(known
            .into_iter()
            .map(|(name, creator)| (name, creator.declaration))
            .collect())
    }
}
