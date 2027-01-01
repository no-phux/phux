//! What a 1.x phux keeps besides the records of its server.

use std::fmt;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use super::{Places, size, take};
use crate::auth::list_credentials;
use crate::workload::WorkloadRegistry;

/// The store of mail and claims is the same file in 2.0.
const WORK: &str =
    "2.0 goes on with the same mail and claims, and `phux mission import` brings the tasks";

/// 2.0 reads the same files.
const DEVICES: &str = "2.0 lets them in as before";

const SCROLLBACK: &str = "stays where it is, and 2.0 does not show it";

const AUTOSAVE: &str = "stays where it is: 2.0 keeps its sessions itself and does not read it";

/// One of these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// What it is, for a program.
    pub what: &'static str,
    /// What there is of it.
    pub found: String,
    /// What would become of it.
    pub fate: &'static str,
    /// Why it could not be looked at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.fault {
            Some(why) => write!(
                f,
                "{}: could not be read, please look at it: {why}",
                self.found
            ),
            None => write!(f, "{}: {}", self.found, self.fate),
        }
    }
}

/// Whatever there is. Nothing is said of what there is none of.
pub(super) fn look(places: &Places, private: &Path) -> Vec<Item> {
    [
        (
            "work",
            "mail, claims and missions",
            WORK,
            work(places, private),
        ),
        (
            "devices",
            "paired devices and keys",
            DEVICES,
            devices(places),
        ),
        (
            "scrollback",
            "saved scrollback",
            SCROLLBACK,
            scrollback(places),
        ),
        ("autosave", "the autosave file", AUTOSAVE, autosave(places)),
    ]
    .into_iter()
    .filter_map(|(what, name, fate, found)| {
        let (found, fault) = match found {
            Ok(found) => (found?, None),
            // One line, whatever is in it.
            Err(why) => (name.to_owned(), Some(why.escape_debug().to_string())),
        };
        Some(Item {
            what,
            found,
            fate,
            fault,
        })
    })
    .collect()
}

type Found = Result<Option<String>, String>;

/// `1 key`, `2 keys`.
fn count(of: u64, one: &str) -> String {
    format!("{of} {one}{}", if of == 1 { "" } else { "s" })
}

/// `2 keys, 1 claim held`, without those there are none of.
fn counts<const N: usize>(all: [(u64, &str, &str); N]) -> Option<String> {
    let some = all.iter().filter(|(of, ..)| *of > 0);
    let some: Vec<_> = some
        .map(|(of, one, more)| format!("{}{more}", count(*of, one)))
        .collect();
    (!some.is_empty()).then(|| some.join(", "))
}

fn work(places: &Places, private: &Path) -> Found {
    if !places.work.exists() {
        return Ok(None);
    }
    let copy = take::take(&places.work, private, "work").map_err(|error| error.to_string())?;
    let count_rows = |sql: &str| -> rusqlite::Result<u64> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        Connection::open_with_flags(&copy.copy, flags)?
            .query_row(sql, [], |row| row.get(0).map(i64::unsigned_abs))
    };
    let now = jiff::Timestamp::now().as_second();
    let rows = || -> rusqlite::Result<[u64; 3]> {
        Ok([
            count_rows("SELECT COUNT(*) FROM mail_delivery WHERE read_at IS NULL")?,
            count_rows(&format!(
                "SELECT COUNT(*) FROM claim WHERE expires_at > {now}"
            ))?,
            count_rows("SELECT COUNT(*) FROM objective WHERE archived = 0")?,
        ])
    };
    let [mail, claims, missions] = rows().map_err(|error| error.to_string())?;
    let open = counts([
        (mail, "message", " nobody has read"),
        (claims, "claim", ""),
        (missions, "open mission task", ""),
    ]);
    Ok(open.or_else(|| Some("mail and missions, all of them done".to_owned())))
}

fn devices(places: &Places) -> Found {
    let tokens = list_credentials(&places.tokens).map_err(|error| error.to_string())?;
    let keys = WorkloadRegistry::load(&places.keys).map_err(|error| error.to_string())?;
    let (mut paired, mut known) = (0, 0);
    for _ in tokens.iter().filter(|token| !token.revoked) {
        paired += 1;
    }
    for _ in (keys.credentials().iter()).filter(|key| key.revoked_at.is_none()) {
        known += 1;
    }
    Ok(counts([(paired, "paired device", ""), (known, "key", "")]))
}

fn scrollback(places: &Places) -> Found {
    let dir = places.store.with_extension("scrollback");
    let entries = match std::fs::read_dir(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        entries => entries.map_err(|error| error.to_string())?,
    };
    let (mut panes, mut bytes) = (0, 0);
    for entry in entries {
        let meta = entry.and_then(|entry| entry.metadata());
        let meta = meta.map_err(|error| error.to_string())?;
        if meta.is_file() {
            panes += 1;
            bytes += meta.len();
        }
    }
    Ok((panes > 0).then(|| {
        format!(
            "saved scrollback of {}, {}",
            count(panes, "pane"),
            size(bytes)
        )
    }))
}

fn autosave(places: &Places) -> Found {
    let meta = match std::fs::metadata(&places.autosave) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        meta => meta.map_err(|error| error.to_string())?,
    };
    let when = meta.modified().map_err(|error| error.to_string())?;
    let when = jiff::Timestamp::try_from(when).map_err(|error| error.to_string())?;
    let when = when.to_zoned(jiff::tz::TimeZone::system());
    let when = when.strftime("%-d %B %Y, %H:%M");
    Ok(Some(format!("the autosave file of {when}")))
}
