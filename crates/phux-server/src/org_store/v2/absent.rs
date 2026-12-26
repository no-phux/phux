//! What each device left for the time it is away. It is one of the server's own
//! values of the host, so no client reads it.

use rusqlite::params;

use super::Store;
use super::data::{RESERVED, Refuse, drop_key, next_revision, one, put};
use super::error::Error;

const HOST: &str = "host";

/// Most devices. More is a client that went wrong.
const MOST: usize = 32;

/// One key for each device, as long as it may be.
fn key_of(device: &str) -> String {
    format!("{}{device}", prefix())
}

fn prefix() -> String {
    format!("{RESERVED}away/")
}

impl Store {
    /// What each device left, by its name.
    pub fn absent(&self) -> Result<Vec<(String, Vec<u8>)>, Error> {
        let prefix = prefix();
        let mut statement = self.conn.prepare_cached(
            "SELECT key, value FROM data
             WHERE at_kind = ?1 AND at_key = x'' AND substr(key, 1, ?2) = ?3
             ORDER BY key",
        )?;
        let length = i64::try_from(prefix.len()).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![HOST, length, prefix], |row| {
            let key: String = row.get(0)?;
            Ok((key[prefix.len()..].to_owned(), row.get(1)?))
        })?;
        rows.map(|row| row.map_err(Error::from)).collect()
    }

    /// Keep that for `device`, or nothing any more. The caller bounds both.
    pub fn put_absent(&mut self, device: &str, left: Option<&[u8]>) -> Result<(), Refuse> {
        let key = key_of(device);
        let had = one(&self.conn, HOST, &[], &key)?.map(|had| had.value);
        if had.as_deref() == left {
            return Ok(());
        }
        if had.is_none() && self.absent()?.len() >= MOST {
            return Err(Refuse::Bound("32 devices left something already"));
        }
        let (shape, tx) = self.begin()?;
        match left {
            Some(left) => {
                let revision = next_revision(shape, &tx)?;
                put(shape, &tx, HOST, &[], &key, left, revision)?;
            }
            None => drop_key(&tx, HOST, &[], &key)?,
        }
        tx.commit()?;
        Ok(())
    }
}
