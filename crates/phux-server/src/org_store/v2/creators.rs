//! Who has registered, and as which generation.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{CreatorGeneration, CreatorName, Home, Model};
use rusqlite::{OptionalExtension as _, Transaction, params};

use super::Store;
use super::error::Error;
use super::rows::{stamp, whole};
use super::write::exec;

/// A creator's registration, as it asks for one.
#[derive(Debug, Clone, Copy)]
pub struct Registration<'a> {
    /// The creator.
    pub creator: &'a CreatorName,
    /// What it declared, as it sent it.
    pub declaration: &'a str,
    /// The hash of the secret that lets it prove later that it is the same
    /// one. The secret itself is never stored.
    pub proof_hash: [u8; 32],
    /// Every earlier generation that still matters: live ones, and those a
    /// run or a stop names. The proofs of all others are forgotten.
    pub held: &'a BTreeSet<CreatorGeneration>,
}

/// What is known about a creator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creator {
    /// Its last generation. Zero: it never registered here.
    pub generation: CreatorGeneration,
    /// When it last registered, or when the first of its blocks came.
    pub seen_at: Stamp,
    /// What it last declared.
    pub declaration: Option<String>,
}

fn generation(value: i64) -> CreatorGeneration {
    CreatorGeneration(u64::try_from(value).unwrap_or(0))
}

impl Store {
    /// Give a creator its next generation. It is on disk when this returns,
    /// so tell the creator only then: a crash can waste a number and never
    /// repeat one.
    ///
    /// # Errors
    ///
    /// [`Error`]; the creator has no new generation.
    pub fn register(
        &mut self,
        registration: &Registration<'_>,
        now: Stamp,
    ) -> Result<CreatorGeneration, Error> {
        let name = registration.creator.as_str();
        let tx = self.begin()?;
        let next: i64 = tx
            .prepare_cached(
                "INSERT INTO creators (name, generation, seen_at, declaration)
                 VALUES (?1, 1, ?2, ?3)
                 ON CONFLICT(name) DO UPDATE SET generation = generation + 1,
                     seen_at = excluded.seen_at, declaration = excluded.declaration
                 RETURNING generation",
            )?
            .query_row(
                params![name, whole(now.as_millis()), registration.declaration],
                |row| row.get(0),
            )?;
        let known: Vec<i64> = tx
            .prepare_cached("SELECT generation FROM registrations WHERE creator = ?1")?
            .query_map([name], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let held = |known: &i64| registration.held.contains(&generation(*known));
        for gone in known.iter().filter(|known| !held(known)) {
            exec(
                &tx,
                "DELETE FROM registrations WHERE creator = ?1 AND generation = ?2",
                params![name, gone],
            )?;
        }
        exec(
            &tx,
            "INSERT INTO registrations (creator, generation, proof_hash) VALUES (?1, ?2, ?3)",
            params![name, next, registration.proof_hash.as_slice()],
        )?;
        tx.commit()?;
        Ok(generation(next))
    }

    /// The generation whose proof hashes to this, so that a creator that
    /// shows it follows from that one. Works across a restart.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn proven(
        &self,
        creator: &CreatorName,
        proof_hash: &[u8; 32],
    ) -> Result<Option<CreatorGeneration>, Error> {
        let found: Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT MAX(generation) FROM registrations WHERE creator = ?1 AND proof_hash = ?2",
            )?
            .query_row(params![creator.as_str(), proof_hash.as_slice()], |row| {
                row.get(0)
            })?;
        Ok(found.map(generation))
    }

    /// What is known about a creator, if anything of it was ever here.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn creator(&self, name: &CreatorName) -> Result<Option<Creator>, Error> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT generation, seen_at, declaration FROM creators WHERE name = ?1",
            )?
            .query_row([name.as_str()], |row| {
                Ok(Creator {
                    generation: generation(row.get(0)?),
                    seen_at: stamp(row.get(1)?),
                    declaration: row.get(2)?,
                })
            })
            .optional()?;
        Ok(found)
    }
}

/// Raise every creator's generation to the highest its runs name. Only a
/// damaged file has one lower, and giving that number out again would let two
/// registrations claim one run. Returns whether any was.
pub(super) fn raise(tx: &Transaction<'_>, model: &Model, now: Stamp) -> Result<bool, Error> {
    let blocks = model.blocks().filter(|block| block.home == Home::Here);
    let blocks = blocks.filter_map(|block| {
        let run = block.run.as_ref()?;
        Some((block.made_by.creator.as_str(), run.generation))
    });
    let stops = model
        .stops()
        .map(|stop| (stop.creator.as_str(), stop.run.generation));
    let mut highest = BTreeMap::new();
    for (name, generation) in blocks.chain(stops) {
        let most = highest.entry(name).or_insert(generation);
        *most = generation.max(*most);
    }
    let mut raised = false;
    for (name, generation) in highest {
        let changed = exec(
            tx,
            "INSERT INTO creators (name, generation, seen_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET generation = excluded.generation
                 WHERE generation < excluded.generation",
            params![name, whole(generation.get()), whole(now.as_millis())],
        )?;
        raised |= changed > 0;
    }
    Ok(raised)
}
