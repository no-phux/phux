//! Comment-preserving `[[remote]]` / `[[satellites]]` registry edits
//! for the CLI and native embedders.
//!
//! [`edit_document`] opens the shared [`ConfigDocument`] transaction with
//! the production guard, following an existing symlink: one target for the
//! sibling advisory lock, read, modify and publish, refusing a dangling link
//! and an observed external change. See [`crate::document`].
use std::path::{Path, PathBuf};

use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

pub use crate::document::ConfigDocument as RegistryEdit;
use crate::document::{ConfigDocument, Guard, SymlinkPolicy};

/// The refusal a registry writer sees when the file changed under it.
const REGISTRY_STALE: &str = "machine registry changed; refresh Machines";

impl ConfigDocument {
    /// Remove one exact root machine, never an inherited or ambiguous entry.
    /// # Errors
    /// Refuses unknown roles, missing entries and duplicate name/endpoint pairs.
    pub fn remove_machine(&mut self, role: &str, name: &str, endpoint: &str) -> Result<(), String> {
        if !matches!(role, "remote" | "satellites") {
            return Err("unknown machine registry role".to_owned());
        }
        let mut tables = tables_mut(self, role)?;
        let matches = machine_indices(&tables, name, endpoint);
        let [index] = matches.as_slice() else {
            return Err(
                "machine is ambiguous or inherited; edit its source configuration".to_owned(),
            );
        };
        tables.remove(*index);
        Ok(())
    }
}

/// Begin a shared registry mutation, acquiring its lock before reading contents.
/// # Errors
/// Refuses busy writers, malformed documents and filesystem errors.
pub fn edit_document(path: &Path) -> Result<RegistryEdit, String> {
    let document =
        ConfigDocument::open(path, Guard::ProductionState, SymlinkPolicy::FollowExisting)?;
    Ok(document.with_stale_message(REGISTRY_STALE))
}

/// Insert a new `key` entry, or rewrite the one at the index `existing`
/// finds, then publish, all under one registry lock.
///
/// `existing` runs after the lock is held, so the index it resolves cannot
/// go stale before the write. `fill` writes the whole entry either way.
///
/// # Errors
/// Lock, parse, lookup and publish failures.
pub fn upsert_machine(
    path: &Path,
    key: &str,
    existing: impl FnOnce() -> Result<Option<usize>, String>,
    fill: impl FnOnce(&mut dyn TableLike),
) -> Result<(), String> {
    let mut doc = edit_document(path)?;
    if let Some(index) = existing()? {
        fill(table_mut(&mut doc, key, index)?);
    } else {
        let mut table = Table::new();
        fill(&mut table);
        tables_mut(&mut doc, key)?.push(table);
    }
    doc.commit()
}

/// Remove the one root `key` entry matching `name` and `endpoint`, under the
/// registry lock. See [`RegistryEdit::remove_machine`].
///
/// # Errors
/// Lock, parse, ambiguity and publish failures.
pub fn remove_machine_entry(
    path: &Path,
    key: &str,
    name: &str,
    endpoint: &str,
) -> Result<(), String> {
    let mut doc = edit_document(path)?;
    doc.remove_machine(key, name, endpoint)?;
    doc.commit()
}

/// Indices of every entry whose `name` and `endpoint` both match exactly.
#[must_use]
pub fn machine_indices(tables: &TableArrayMut<'_>, name: &str, endpoint: &str) -> Vec<usize> {
    tables
        .iter()
        .enumerate()
        .filter_map(|(index, table)| {
            (table.get("name").and_then(Item::as_str) == Some(name)
                && table.get("endpoint").and_then(Item::as_str) == Some(endpoint))
            .then_some(index)
        })
        .collect()
}

/// Write `key`, or remove it when `value` is `None`, so rewriting an entry
/// never keeps a stale field the new entry omitted.
pub fn set_or_remove<V: Into<Value>>(
    table: &mut (impl TableLike + ?Sized),
    key: &str,
    value: Option<V>,
) {
    match value {
        Some(value) => {
            table.insert(key, toml_edit::value(value));
        }
        None => {
            table.remove(key);
        }
    }
}

/// Refuse a second entry with an already-seen name: one name must resolve
/// to exactly one machine. `role` names the registry in the error.
///
/// # Errors
/// `duplicate {role} name '...'` for the first repeated name.
pub fn reject_duplicate_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    role: &str,
) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!(
                "duplicate {role} name {}",
                phux_protocol::text::quoted(name)
            ));
        }
    }
    Ok(())
}

/// The trimmed machine name, or `None` when it is empty or contains `/` or
/// `:` (the separators of the endpoint and selector grammars). Each registry
/// adds its own rules and error wording on top.
#[must_use]
pub fn plain_machine_name(name: &str) -> Option<&str> {
    let trimmed = name.trim();
    (!trimmed.is_empty() && !trimmed.contains('/') && !trimmed.contains(':')).then_some(trimmed)
}

/// Require an absolute token-file path.
///
/// The file is read later by a process whose working directory is unrelated to where it was registered, so a
/// relative path would silently point elsewhere. Existence is not required:
/// pairing material may land after registration.
///
/// # Errors
/// `{role} token-file must be an absolute path (got ...)`.
pub fn validate_token_file(path: &Path, role: &str) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(format!(
            "{role} token-file must be an absolute path (got {})",
            path.display()
        ));
    }
    Ok(path.to_path_buf())
}

/// Mutable view of a `[[key]]` array of tables or an inline `key = [{ ... }]`
/// array of inline tables.
#[derive(Debug)]
pub enum TableArrayMut<'doc> {
    /// Standard `[[key]]` array of tables.
    Tables(&'doc mut ArrayOfTables),
    /// Inline `key = [{ ... }]` array of inline tables.
    Inline(&'doc mut Array),
}

impl<'doc> TableArrayMut<'doc> {
    /// Number of table entries in the array.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Tables(tables) => tables.len(),
            Self::Inline(array) => array.len(),
        }
    }

    /// Whether the array holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Borrow the entry at `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&dyn TableLike> {
        match self {
            Self::Tables(tables) => tables.get(index).map(|table| table as &dyn TableLike),
            Self::Inline(array) => array
                .get(index)
                .and_then(Value::as_inline_table)
                .map(|table| table as &dyn TableLike),
        }
    }

    /// Mutably borrow the entry at `index`.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut dyn TableLike> {
        match self {
            Self::Tables(tables) => tables
                .get_mut(index)
                .map(|table| table as &mut dyn TableLike),
            Self::Inline(array) => array
                .get_mut(index)
                .and_then(Value::as_inline_table_mut)
                .map(|table| table as &mut dyn TableLike),
        }
    }

    /// Consume this view to mutably borrow the entry at `index` for `'doc`.
    #[must_use]
    pub fn into_entry_mut(self, index: usize) -> Option<&'doc mut dyn TableLike> {
        match self {
            Self::Tables(tables) => tables
                .get_mut(index)
                .map(|table| table as &mut dyn TableLike),
            Self::Inline(array) => array
                .get_mut(index)
                .and_then(Value::as_inline_table_mut)
                .map(|table| table as &mut dyn TableLike),
        }
    }

    /// Iterate over every entry in order.
    pub fn iter(&self) -> impl Iterator<Item = &dyn TableLike> {
        (0..self.len()).filter_map(|index| self.get(index))
    }

    /// Append `table`, preserving the array's `[[key]]` or inline syntax.
    pub fn push(&mut self, table: Table) {
        match self {
            Self::Tables(tables) => tables.push(table),
            Self::Inline(array) => push_inline(array, table),
        }
    }

    /// Remove the entry at `index`.
    pub fn remove(&mut self, index: usize) {
        match self {
            Self::Tables(tables) => {
                tables.remove(index);
            }
            Self::Inline(array) => {
                array.remove(index);
                if array.is_empty() {
                    array.set_trailing_comma(false);
                }
            }
        }
    }
}

fn push_inline(array: &mut Array, table: Table) {
    let mut inline = table.into_inline_table();
    inline.fmt();
    if let Some(prefix) = multiline_entry_prefix(array) {
        inline.decor_mut().set_prefix(prefix);
        inline.decor_mut().set_suffix("");
        array.push_formatted(Value::InlineTable(inline));
    } else {
        array.push(Value::InlineTable(inline));
    }
}

/// If `array` already puts entries on separate lines, reuse the last entry's
/// newline and indentation without copying any preceding comment lines.
fn multiline_entry_prefix(array: &Array) -> Option<String> {
    let prefix = array.iter().last()?.decor().prefix()?.as_str()?;
    let newline = prefix.rfind('\n')?;
    Some(prefix[newline..].to_owned())
}

/// Read-only entries of `key` when spelled as `[[key]]` or as an inline array
/// of inline tables (`key = [{ ... }]`). Returns `None` if absent or malformed.
#[must_use]
pub fn table_entries<'doc>(doc: &'doc DocumentMut, key: &str) -> Option<Vec<&'doc dyn TableLike>> {
    match doc.get(key)? {
        Item::ArrayOfTables(tables) => {
            Some(tables.iter().map(|table| table as &dyn TableLike).collect())
        }
        Item::Value(Value::Array(array)) if array.iter().all(Value::is_inline_table) => Some(
            array
                .iter()
                .filter_map(Value::as_inline_table)
                .map(|table| table as &dyn TableLike)
                .collect(),
        ),
        _ => None,
    }
}

/// The array of tables under `key` (`[[key]]` or inline `key = [{ ... }]`),
/// creating `[[key]]` when absent.
///
/// # Errors
///
/// Returns an error if `key` is present with a non-table-array value.
pub fn tables_mut<'doc>(
    doc: &'doc mut DocumentMut,
    key: &str,
) -> Result<TableArrayMut<'doc>, String> {
    let item = doc
        .as_table_mut()
        .entry(key)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    match item {
        Item::ArrayOfTables(tables) => Ok(TableArrayMut::Tables(tables)),
        Item::Value(Value::Array(array)) if array.iter().all(Value::is_inline_table) => {
            Ok(TableArrayMut::Inline(array))
        }
        _ => Err(format!("`{key}` must be an array of tables")),
    }
}

/// One entry of the array of tables under `key`.
///
/// # Errors
///
/// Returns an error if `key` is not an array of tables or `index` is missing.
pub fn table_mut<'doc>(
    doc: &'doc mut DocumentMut,
    key: &str,
    index: usize,
) -> Result<&'doc mut dyn TableLike, String> {
    tables_mut(doc, key)?
        .into_entry_mut(index)
        .ok_or_else(|| format!("`{key}` registry index {index} disappeared"))
}

/// Validate a SHA-256 certificate pin: 64 hex digits, optionally with the
/// `AB:CD:...` separators `phux pair` prints. Catching a truncated paste at
/// registration beats a baffling handshake failure later.
pub fn validate_fingerprint(fingerprint: &str, what: &str) -> Result<String, String> {
    let trimmed = fingerprint.trim();
    let hex_digits = trimmed.chars().filter(char::is_ascii_hexdigit).count();
    let separators_only = trimmed
        .chars()
        .all(|c| c.is_ascii_hexdigit() || c == ':' || c.is_whitespace());
    if hex_digits == 64 && separators_only {
        Ok(trimmed.to_owned())
    } else {
        Err(format!(
            "{what} cert-fingerprint must be a SHA-256 fingerprint (64 hex digits, \
             optionally colon-separated) as printed by `phux pair`"
        ))
    }
}

#[cfg(test)]
mod tests;
