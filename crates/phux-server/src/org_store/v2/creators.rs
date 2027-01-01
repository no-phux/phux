//! Who has registered, and as which generation.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{BlockKey, CreatorGeneration, CreatorName, Home, Model, RunId};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::Store;
use super::error::Error;
use super::mend::{Aside, Then};
use super::rows::{PAST_ANY, integer, number, stamp, text, text_value};
use super::table::{self, Raw, Shape};
use super::write::Db;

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
    /// The lines, each by its proof's hash, that a live connection, a run or a
    /// stop depends on. The newest registration of each stays.
    pub held: &'a BTreeSet<[u8; 32]>,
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

/// The proof hashes of the lines a run began in and was last held by.
pub type LineHashes = [[u8; 32]; 2];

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
        let (shape, tx) = self.begin()?;
        let db = Db {
            tx: &tx,
            shape,
            now,
        };
        let known = known(&db, name)?.map_or(0, |creator| creator.generation.get());
        let next = known.max(floor(&db)?) + 1;
        let declaration = text_value(registration.declaration);
        db.put_creator(name, next, now, declaration)?;
        for gone in outlived(&db, registration)? {
            let keys = [text_value(name), integer(gone.get())];
            table::drop(&tx, table::REGISTRATIONS, &keys)?;
        }
        let values = vec![
            text_value(name),
            integer(next),
            Value::Blob(registration.proof_hash.to_vec()),
        ];
        shape.put(&tx, table::REGISTRATIONS, values)?;
        tx.commit()?;
        Ok(CreatorGeneration(next))
    }

    /// Every registration of a creator that is still kept, and the hash of
    /// its proof. Those with one hash follow from one another. Works across a
    /// restart.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn registrations(
        &self,
        creator: &CreatorName,
    ) -> Result<BTreeMap<CreatorGeneration, [u8; 32]>, Error> {
        let sql = "SELECT generation, proof_hash FROM registrations WHERE creator = ?1";
        let mut all = self.conn.prepare_cached(sql)?;
        let rows = all.query_map([creator.as_str()], |row| {
            Ok((generation(row.get(0)?), row.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The lines of every run on record, each by its proof's hash: the one it
    /// began in, and the one that had it last.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn homes(&self) -> Result<BTreeMap<(BlockKey, RunId), LineHashes>, Error> {
        let sql = "SELECT block, run, began, last FROM homes";
        let mut all = self.conn.prepare(sql)?;
        let rows = all.query_map([], |row| {
            let run: i64 = row.get(1)?;
            let run = RunId(u64::try_from(run).unwrap_or(0));
            let lines = [row.get(2)?, row.get(3)?];
            Ok(((BlockKey::from_bytes(row.get(0)?), run), lines))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// How many bytes each block has saved.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn saved_bytes(&self) -> Result<BTreeMap<BlockKey, u64>, Error> {
        let sql = "SELECT block, LENGTH(saved) FROM payloads WHERE saved IS NOT NULL";
        let mut all = self.conn.prepare(sql)?;
        let rows = all.query_map([], |row| {
            let bytes: i64 = row.get(1)?;
            Ok((
                BlockKey::from_bytes(row.get(0)?),
                u64::try_from(bytes).unwrap_or(0),
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forget every proof a creator was ever given: whoever shows one from
    /// now on is refused, and can only start anew. For an owner who thinks
    /// that one was stolen. Its blocks, runs and counter stay.
    ///
    /// # Errors
    ///
    /// [`Error`]; every proof still counts.
    pub fn cancel_proofs(&mut self, creator: &CreatorName) -> Result<(), Error> {
        let (_, tx) = self.begin()?;
        tx.execute(
            "DELETE FROM registrations WHERE creator = ?1",
            [creator.as_str()],
        )?;
        tx.commit()?;
        // What is gone must not be read from the write-ahead file either.
        self.fold_soon();
        Ok(())
    }

    /// What is known about a creator, if anything of it was ever here.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn creator(&self, name: &CreatorName) -> Result<Option<Creator>, Error> {
        known_in(&self.conn, &self.shape, name.as_str())
    }

    /// Every creator that was ever here, by name. One that never registered
    /// has no declaration.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn creators(&self) -> Result<Vec<(CreatorName, Creator)>, Error> {
        let mut found = Vec::new();
        self.shape.each(&self.conn, table::CREATORS, |raw| {
            let Some(name) =
                text(Some(raw.get("name"))).and_then(|name| name.parse::<CreatorName>().ok())
            else {
                return Ok(());
            };
            found.push((
                name,
                Creator {
                    generation: generation(number(Some(raw.get("generation"))).unwrap_or_default()),
                    seen_at: stamp(number(Some(raw.get("seen_at"))).unwrap_or_default()),
                    declaration: text(Some(raw.get("declaration"))).map(str::to_owned),
                },
            ));
            Ok(())
        })?;
        found.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(found)
    }
}

/// Lines nothing depends on whose newest proof is kept all the same, for each
/// creator. One that never shows its proof starts a line every time, and
/// would fill the store.
pub const IDLE_LINES: usize = 1000;

/// The registrations nobody needs any more once another is made: all but the
/// newest of each line, and the oldest of the lines nothing depends on.
fn outlived(db: &Db<'_>, registration: &Registration<'_>) -> Result<Vec<CreatorGeneration>, Error> {
    let mut all = db.tx.prepare_cached(
        "SELECT generation, proof_hash FROM registrations WHERE creator = ?1
         ORDER BY generation DESC",
    )?;
    let rows = all.query_map([registration.creator.as_str()], |row| {
        Ok((generation(row.get(0)?), row.get(1)?))
    })?;
    let mut lines = BTreeSet::from([registration.proof_hash]);
    let mut idle = 0;
    let mut gone = Vec::new();
    for row in rows {
        let (generation, line): (CreatorGeneration, [u8; 32]) = row?;
        let is_newest = lines.insert(line);
        let is_held = registration.held.contains(&line);
        idle += usize::from(is_newest && !is_held);
        if !is_newest || (!is_held && idle > IDLE_LINES) {
            gone.push(generation);
        }
    }
    Ok(gone)
}

/// The name in `meta` of a generation no creator is given that one or a lower
/// one of any more. There is one only after registrations were lost, whose
/// creators nobody here may have heard of.
pub(super) const FLOOR: &str = "generation_floor";

fn floor(db: &Db<'_>) -> Result<u64, Error> {
    let raw = db.shape.one(db.tx, table::META, &[text_value(FLOOR)])?;
    let floor = raw.and_then(|raw| match raw.get("v") {
        Value::Blob(bytes) => bytes.as_slice().try_into().ok(),
        _ => None,
    });
    Ok(floor.map_or(0, u64::from_be_bytes))
}

fn known(db: &Db<'_>, name: &str) -> Result<Option<Creator>, Error> {
    known_in(db.tx, db.shape, name)
}

fn known_in(conn: &Connection, shape: &Shape, name: &str) -> Result<Option<Creator>, Error> {
    let raw = shape.one(conn, table::CREATORS, &[text_value(name)])?;
    Ok(raw.map(|raw| Creator {
        generation: generation(number(Some(raw.get("generation"))).unwrap_or_default()),
        seen_at: stamp(number(Some(raw.get("seen_at"))).unwrap_or_default()),
        declaration: text(Some(raw.get("declaration"))).map(str::to_owned),
    }))
}

/// A counter for every creator a new store names, at what it is named with.
pub(super) fn first(db: &Db<'_>, model: &Model) -> Result<(), Error> {
    for (name, generation) in highest(db, model)? {
        db.put_creator(&name, generation, db.now, Value::Null)?;
    }
    Ok(())
}

/// What a start found out about creators before their damaged rows went.
#[derive(Debug, Default)]
pub(super) struct Doubts {
    /// Creators whose counter or a registration of whose was damaged.
    pub(super) creators: BTreeSet<String>,
    /// Set when commits are missing, which may have been registrations: the
    /// highest generation known from elsewhere, and how many to skip then.
    pub(super) all: Option<(u64, u64)>,
}

impl Doubts {
    pub(super) fn note(&mut self, aside: &Aside<'_>) {
        for (raw, _, then) in &aside.found {
            let name = match raw.def.name {
                "creators" => raw.get("name"),
                "registrations" => raw.get("creator"),
                _ => continue,
            };
            match (name, then) {
                (_, Then::Write(_)) => {}
                (Value::Text(name), _) => drop(self.creators.insert(name.clone())),
                // It may have been anyone's.
                _ => self.all = self.all.or(Some((0, PAST_ANY))),
            }
        }
    }
}

/// See to it that no generation is given out twice.
///
/// A counter that can't be trusted goes far past every generation that is
/// still named anywhere: how many were given out since is not known.
pub(super) fn raise(db: &Db<'_>, model: &Model, mut doubts: Doubts) -> Result<(), Error> {
    let highest = highest(db, model)?;
    for name in highest.keys() {
        if known(db, name)?.is_none() {
            doubts.creators.insert(name.clone());
        }
    }
    if let Some((known, skip)) = doubts.all {
        let sql = "SELECT COALESCE(MAX(generation), 0) FROM creators";
        let most: i64 = db.tx.query_row(sql, [], |row| row.get(0))?;
        let most = generation(most).get().max(floor(db)?).max(known);
        let most = highest.values().copied().fold(most, u64::max);
        db.put_meta(FLOOR, &(most + skip).to_be_bytes())?;
    }
    let names: BTreeSet<_> = highest.keys().chain(&doubts.creators).cloned().collect();
    for name in names {
        let is_doubted = doubts.creators.contains(&name);
        let creator = known(db, &name)?;
        let has = creator
            .as_ref()
            .map_or(0, |creator| creator.generation.get());
        let most = highest.get(&name).copied().unwrap_or(0);
        let next = if is_doubted {
            has.max(most).max(past_runs(db, &name)?) + PAST_ANY
        } else {
            has.max(most)
        };
        if next == has {
            continue;
        }
        let why = format!("the generation of {name} was lost, and goes on after {next}");
        db.shelve("creators", Value::Null, "{}".to_owned(), &why)?;
        let seen = creator.as_ref().map_or(db.now, |creator| creator.seen_at);
        let declared = creator.and_then(|creator| creator.declaration);
        db.put_creator(&name, next, seen, declared.map_or(Value::Null, Value::Text))?;
    }
    Ok(())
}

/// The highest generation a store gave out, and whether every row that could
/// say so was whole.
pub(super) fn given_out(conn: &Connection, shape: &Shape) -> Result<(u64, bool), Error> {
    let mut most = 0;
    let mut is_whole = true;
    let mut see = |raw: &Raw<'_>, column: &str| {
        is_whole &= raw.is_whole();
        if raw.is_whole() {
            let number = number(Some(raw.get(column))).unwrap_or(0);
            most = generation(number).get().max(most);
        }
    };
    for def in [table::CREATORS, table::REGISTRATIONS] {
        shape.each(conn, def, |raw| {
            see(&raw, "generation");
            Ok(())
        })?;
    }
    Ok((most, is_whole))
}

/// The highest generation each creator is named with by a block, a stop or a
/// registration.
fn highest(db: &Db<'_>, model: &Model) -> Result<BTreeMap<String, u64>, Error> {
    let mut highest: BTreeMap<String, u64> = BTreeMap::new();
    let mut name = |name: &str, generation: u64| {
        let most = highest.entry(name.to_owned()).or_default();
        *most = generation.max(*most);
    };
    for block in model.blocks() {
        let run = block.run.as_ref().filter(|_| block.home == Home::Here);
        let generation = run.map_or(0, |run| run.generation.get());
        name(block.made_by.creator.as_str(), generation);
    }
    for stop in model.stops() {
        name(stop.creator.as_str(), stop.run.generation.get());
    }
    let sql = "SELECT creator, MAX(generation) FROM registrations GROUP BY creator";
    let mut registered = db.tx.prepare(sql)?;
    let mut rows = registered.query([])?;
    while let Some(row) = rows.next()? {
        name(&row.get::<_, String>(0)?, generation(row.get(1)?).get());
    }
    Ok(highest)
}

/// The highest generation in the earlier runs of a creator's blocks, and of
/// blocks that are gone: nobody knows whose those were.
fn past_runs(db: &Db<'_>, name: &str) -> Result<u64, Error> {
    let most: Option<i64> = db.tx.query_row(
        "SELECT MAX(json_extract(runs.record, '$.generation'))
         FROM runs LEFT JOIN blocks ON blocks.key = runs.block
         WHERE blocks.creator = ?1 OR blocks.key IS NULL",
        [name],
        |row| row.get(0),
    )?;
    Ok(generation(most.unwrap_or(0)).get())
}
