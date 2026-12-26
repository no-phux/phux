//! When each person was last shown each session, and where in it. It is kept
//! beside the session, as one of the server's own values there, and goes with it.

use phux_core::block::{BlockKey, TabKey};
use phux_core::{PrincipalId, SessionKey, Stamp};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::Store;
use super::data::{RESERVED, Refuse, one, put};
use super::error::Error;

const SESSION: &str = "session";

/// How [`Row`] is written now. Another one is of a later server.
const VERSION: u32 = 1;

/// What is kept of it, as JSON.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Row {
    v: u32,
    at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
}

/// A tab, and the block in it that had the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// It may be gone, or be in another session.
    pub tab: TabKey,
    /// It may be gone, or be in another tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<BlockKey>,
}

/// One that can't be read counts as never.
fn read(value: &[u8]) -> Option<Row> {
    let row = serde_json::from_slice::<Row>(value);
    row.ok().filter(|row| row.v == VERSION)
}

impl Store {
    /// The sessions `person` was shown, the last one first.
    pub fn shown(&self, person: &PrincipalId) -> Result<Vec<(SessionKey, Stamp)>, Error> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT at_key, value FROM data WHERE at_kind = ?1 AND key = ?2")?;
        let rows = statement.query_map(params![SESSION, key_of(person)], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut all = Vec::new();
        for row in rows {
            let (session, value) = row?;
            if let (Ok(session), Some(kept)) = (session.try_into(), read(&value)) {
                all.push((SessionKey::from_bytes(session), Stamp(kept.at)));
            }
        }
        all.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        Ok(all)
    }

    /// `person` is shown `session` now. Later than all they were shown before,
    /// whatever the clock says. Nothing is written when it was the last one.
    pub fn show(
        &mut self,
        person: &PrincipalId,
        session: SessionKey,
        now: Stamp,
    ) -> Result<(), Refuse> {
        let last = self.shown(person)?.first().copied();
        if last.is_some_and(|(last, _)| last == session) {
            return Ok(());
        }
        let after = last.map_or(0, |(_, at)| at.as_millis().saturating_add(1));
        self.change_row(person, session, |row| row.at = now.as_millis().max(after))
    }

    /// Where `person` was last in `session`.
    pub fn place(
        &self,
        person: &PrincipalId,
        session: SessionKey,
    ) -> Result<Option<Place>, Refuse> {
        let had = one(&self.conn, SESSION, session.as_bytes(), &key_of(person))?;
        Ok(had.and_then(|had| read(&had.value)?.place))
    }

    /// `person` is there in `session`, which it was shown before.
    pub fn put_place(
        &mut self,
        person: &PrincipalId,
        session: SessionKey,
        place: Place,
    ) -> Result<(), Refuse> {
        if self.place(person, session)? == Some(place) {
            return Ok(());
        }
        self.change_row(person, session, |row| row.place = Some(place))
    }

    fn change_row(
        &mut self,
        person: &PrincipalId,
        session: SessionKey,
        change: impl FnOnce(&mut Row),
    ) -> Result<(), Refuse> {
        let key = key_of(person);
        let (shape, tx) = self.begin()?;
        let had = one(&tx, SESSION, session.as_bytes(), &key)?;
        let revision = had.as_ref().map_or(1, |had| had.revision.saturating_add(1));
        let mut row = had.and_then(|had| read(&had.value)).unwrap_or(Row {
            v: VERSION,
            at: 0,
            place: None,
        });
        change(&mut row);
        let value = serde_json::to_vec(&row).map_err(Error::from)?;
        put(
            shape,
            &tx,
            SESSION,
            session.as_bytes(),
            &key,
            &value,
            revision,
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// A digest, since a name may be longer than a key.
fn key_of(person: &PrincipalId) -> String {
    let who = match person {
        PrincipalId::Owner => "owner".to_owned(),
        PrincipalId::System => "system".to_owned(),
        PrincipalId::Credential(name) => format!("credential:{name}"),
    };
    format!("{RESERVED}shown/{}", hex::encode(Sha256::digest(who)))
}
