//! The 2.0 store as the registry's storage.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{BlockKey, CreatorGeneration, CreatorName, Payload, Transition};

use crate::creators::{Beside, Homes, Keep, Lines, ProofHash};
use crate::org_store::v2::{self, Error, Registration, Store};

/// The store, and how far its journal is.
#[derive(Debug)]
pub(super) struct Stored {
    store: Store,
    seq: u64,
}

impl Stored {
    pub(super) const fn new(store: Store, seq: u64) -> Self {
        Self { store, seq }
    }

    pub(super) const fn store(&self) -> &Store {
        &self.store
    }

    pub(super) const fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }
}

impl Keep for Stored {
    type Error = Error;

    fn register(
        &mut self,
        creator: &CreatorName,
        declaration: &str,
        proof_hash: ProofHash,
        held: &BTreeSet<ProofHash>,
        now: Stamp,
    ) -> Result<CreatorGeneration, Error> {
        let asked = Registration {
            creator,
            declaration,
            proof_hash,
            held,
        };
        self.store.register(&asked, now)
    }

    fn knows_proof(&self, creator: &CreatorName, hash: &ProofHash) -> Result<bool, Error> {
        let known = self.store.registrations(creator)?;
        Ok(known.values().any(|known| known == hash))
    }

    fn homes(&self) -> Result<Homes, Error> {
        let homes = self.store.homes()?.into_iter();
        Ok(homes
            .map(|(run, [began, last])| (run, Lines { began, last }))
            .collect())
    }

    fn cancel_proofs(&mut self, creator: &CreatorName) -> Result<(), Error> {
        self.store.cancel_proofs(creator)
    }

    fn commit(
        &mut self,
        transition: &Transition,
        beside: &Beside,
        now: Stamp,
    ) -> Result<(), Error> {
        let homes = beside.homes.iter();
        let beside = v2::Beside {
            options: beside.options.clone(),
            saved: beside.saved.clone(),
            forget: beside.forget.clone(),
            homes: homes
                .map(|(run, lines)| (*run, [lines.began, lines.last]))
                .collect(),
        };
        let next = self.seq + 1;
        self.store.commit(transition, &beside, next, now)?;
        self.seq = next;
        Ok(())
    }

    fn payload(&self, block: BlockKey) -> Result<Option<Payload>, Error> {
        self.store.payload(block)
    }

    fn saved_bytes(&self) -> Result<BTreeMap<BlockKey, u64>, Error> {
        self.store.saved_bytes()
    }

    fn known_creators(&self) -> Result<Vec<(CreatorName, Option<String>)>, Error> {
        let known = self.store.creators()?;
        Ok(known
            .into_iter()
            .map(|(name, creator)| (name, creator.declaration))
            .collect())
    }
}
