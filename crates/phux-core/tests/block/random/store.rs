//! What a host has on disk: rows as text, written only from the deltas it
//! was given. Anything a delta forgets is missing after the next restart.

use std::collections::BTreeMap;

use phux_core::SessionKey;
use phux_core::block::{
    Alias, BlockKey, Delta, HostKey, Model, Rows, Transition, read_row, write_row,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// A kind of row, in the order [`super::newer`] numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Table {
    Block,
    Tab,
    Session,
    Close,
    External,
    Owed,
    Stop,
    Receipt,
    /// What a store keeps beside a block: its options, its saved state, and
    /// that it went.
    Options,
    Saved,
    Gone,
}

pub struct Store {
    host: HostKey,
    intake: SessionKey,
    next_alias: Alias,
    pub rows: BTreeMap<(Table, String), String>,
}

fn text<T: Serialize>(row: &T) -> String {
    write_row(row).expect("every committed row can be written")
}

fn read<T: DeserializeOwned>(text: &str) -> T {
    read_row(text).expect("every written row can be read")
}

impl Store {
    pub fn of(model: &Model) -> Self {
        let rows = model.clone().into_rows();
        let mut store = Self {
            host: rows.host,
            intake: rows.intake,
            next_alias: rows.next_alias,
            rows: BTreeMap::new(),
        };
        for row in &rows.sessions {
            store.put(Table::Session, row.key.to_string(), row);
        }
        for row in &rows.tabs {
            store.put(Table::Tab, row.key.to_string(), row);
        }
        for row in &rows.blocks {
            store.put(Table::Block, row.key.to_string(), row);
        }
        for row in &rows.closes {
            store.put(Table::Close, row.close.to_string(), row);
        }
        for row in &rows.owed {
            store.put(Table::Owed, format!("{} {}", row.host, row.block), row);
        }
        for row in &rows.stops {
            store.put(Table::Stop, format!("{} {}", row.block, row.run.id), row);
        }
        for row in &rows.blocks {
            store.put(Table::Options, row.key.to_string(), &[7_u8; 32]);
        }
        for row in &rows.externals {
            store.put(Table::External, format!("{} {}", row.creator, row.id), row);
        }
        for row in &rows.receipts {
            store.put(Table::Receipt, row.operation.to_string(), row);
        }
        store
    }

    fn put<T: Serialize>(&mut self, table: Table, key: String, row: &T) {
        self.rows.insert((table, key), text(row));
    }

    fn drop(&mut self, table: Table, key: String) {
        self.rows.remove(&(table, key));
    }

    pub fn write(&mut self, transition: &Transition) {
        for delta in &transition.deltas {
            match delta {
                Delta::PutSession(row) => self.put(Table::Session, row.key.to_string(), &**row),
                Delta::DropSession(key) => self.drop(Table::Session, key.to_string()),
                Delta::PutTab(row) => self.put(Table::Tab, row.key.to_string(), &**row),
                Delta::DropTab(key) => self.drop(Table::Tab, key.to_string()),
                Delta::PutBlock(row) => self.put(Table::Block, row.key.to_string(), &**row),
                Delta::PutOptions(key, digest) => {
                    self.put(Table::Options, key.to_string(), digest);
                }
                Delta::PutSaved(key, digest) => self.put(Table::Saved, key.to_string(), digest),
                Delta::DropSaved(key) => self.drop(Table::Saved, key.to_string()),
                Delta::DropBlock(key) => {
                    for table in [Table::Block, Table::Options, Table::Saved] {
                        self.drop(table, key.to_string());
                    }
                    self.put(Table::Gone, key.to_string(), key);
                }
                Delta::DropTombstone(key) => self.drop(Table::Gone, key.to_string()),
                Delta::PutClose(row) => self.put(Table::Close, row.close.to_string(), &**row),
                Delta::DropClose(key) => self.drop(Table::Close, key.to_string()),
                Delta::PutOwed(row) => {
                    self.put(Table::Owed, format!("{} {}", row.host, row.block), &**row);
                }
                Delta::DropOwed(host, block) => self.drop(Table::Owed, format!("{host} {block}")),
                Delta::PutStop(row) => {
                    self.put(Table::Stop, format!("{} {}", row.block, row.run.id), &**row);
                }
                Delta::DropStop(block, run) => self.drop(Table::Stop, format!("{block} {run}")),
                Delta::PutReceipt(row) => {
                    self.put(Table::Receipt, row.operation.to_string(), &**row);
                }
                Delta::PutExternal(row) => {
                    let key = format!("{} {}", row.creator, row.id);
                    self.put(Table::External, key, &**row);
                }
                Delta::DropExternal(creator, id) => {
                    self.drop(Table::External, format!("{creator} {id}"));
                }
                Delta::PastRun(..) => {}
                Delta::NextAlias(next) => self.next_alias = *next,
            }
        }
        if let Some(receipt) = &transition.receipt {
            self.put(Table::Receipt, receipt.operation.to_string(), receipt);
        }
    }

    pub fn forget(&mut self, operation: phux_core::OperationId) {
        self.drop(Table::Receipt, operation.to_string());
    }

    /// Whether a block has a row in a table beside its own.
    pub fn has(&self, table: Table, block: BlockKey) -> bool {
        self.rows.contains_key(&(table, block.to_string()))
    }

    fn all<T: DeserializeOwned>(&self, table: Table) -> Vec<T> {
        let rows = self.rows.iter().filter(|((of, _), _)| *of == table);
        rows.map(|(_, text)| read(text)).collect()
    }

    /// What a server that starts now finds.
    pub fn load(&self) -> Result<Model, String> {
        let rows = Rows {
            host: self.host,
            intake: self.intake,
            next_alias: self.next_alias,
            sessions: self.all(Table::Session),
            tabs: self.all(Table::Tab),
            blocks: self.all(Table::Block),
            closes: self.all(Table::Close),
            owed: self.all(Table::Owed),
            stops: self.all(Table::Stop),
            externals: self.all(Table::External),
            receipts: self.all(Table::Receipt),
        };
        Model::load(rows).map_err(|broken| format!("{broken:?}"))
    }

    /// Change one row as a newer build would.
    pub fn edit(&mut self, table: Table, nth: u8, change: impl FnOnce(&mut Value)) {
        let of_table = self.rows.iter_mut().filter(|((of, _), _)| *of == table);
        let mut rows: Vec<_> = of_table.map(|(_, text)| text).collect();
        if rows.is_empty() {
            return;
        }
        let at = usize::from(nth) % rows.len();
        let mut row: Value = read(rows[at]);
        change(&mut row);
        *rows[at] = text(&row);
    }
}
