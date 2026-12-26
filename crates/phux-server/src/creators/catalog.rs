//! Who can make blocks, including a creator that is not connected now.
//!
//! The store remembers everyone who was ever here. A live registration is
//! what it declares now, and wins over that memory.

use std::collections::BTreeMap;

use phux_core::block::CreatorName;
use phux_resource::creator::Declaration;
use serde_json::Value;

use super::registry::{Conn, ConnId, Registry, newest_of, store};
use super::{Around, Keep};

/// One creator the registry knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Its name.
    pub name: CreatorName,
    /// What it last declared. Absent if it never has, or the text can't be
    /// read.
    pub declaration: Option<Declaration>,
    /// Whether a registration of it is connected.
    pub up: bool,
    /// How many blocks it has.
    pub blocks: u32,
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Every creator known here, connected or not.
    ///
    /// # Errors
    ///
    /// [`super::Failed::Store`] when what is stored can't be read.
    pub fn known(&self) -> Result<Vec<Known>, super::Failed> {
        let stored = self.keep.known_creators().map_err(|error| store(&error))?;
        let mut texts: BTreeMap<CreatorName, Option<String>> = stored.into_iter().collect();
        for block in self.model.blocks() {
            texts.entry(block.made_by.creator.clone()).or_default();
        }
        for conn in self.conns.values() {
            if conn.registered.is_some() {
                texts.entry(conn.name.clone()).or_default();
            }
        }
        let known = texts.into_iter().map(|(name, text)| {
            let live = live(&self.conns, &name).cloned();
            let declaration = live.or_else(|| text.as_deref().and_then(read_declaration));
            let blocks = self
                .model
                .blocks()
                .filter(|block| block.made_by.creator == name)
                .count();
            Known {
                up: self.up.contains_key(&name),
                name,
                declaration,
                blocks: u32::try_from(blocks).unwrap_or(u32::MAX),
            }
        });
        Ok(known.collect())
    }
}

/// The declaration of a connected registration. A listed one, which may start
/// things, wins over one that has not said its whole list yet.
fn live<'a>(conns: &'a BTreeMap<ConnId, Conn>, name: &CreatorName) -> Option<&'a Declaration> {
    if let Some((_, at)) = newest_of(conns, name) {
        return Some(&at.declaration);
    }
    let mut conns = conns.values().filter(|conn| conn.name == *name);
    conns.find_map(|conn| conn.registered.as_ref().map(|at| &at.declaration))
}

fn read_declaration(text: &str) -> Option<Declaration> {
    let value: Value = serde_json::from_str(text).ok()?;
    Declaration::read(&value).ok().map(|read| read.declaration)
}
