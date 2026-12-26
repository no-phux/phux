//! When each person was last shown each session. It is kept beside the
//! session, as one of the server's own values there, and goes with it.

use phux_core::{PrincipalId, SessionKey, Stamp};
use rusqlite::params;
use sha2::{Digest as _, Sha256};

use super::Store;
use super::data::{RESERVED, Refuse, one, put};
use super::error::Error;

const SESSION: &str = "session";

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
            let (session, at) = row?;
            // One that can't be read counts as never.
            if let (Ok(session), Ok(at)) = (session.try_into(), at.try_into()) {
                let at = Stamp(u64::from_be_bytes(at));
                all.push((SessionKey::from_bytes(session), at));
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
        let at = now.as_millis().max(after).to_be_bytes();
        let key = key_of(person);
        let (shape, tx) = self.begin()?;
        let had = one(&tx, SESSION, session.as_bytes(), &key)?;
        let revision = had.map_or(1, |had| had.revision.saturating_add(1));
        put(shape, &tx, SESSION, session.as_bytes(), &key, &at, revision)?;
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
