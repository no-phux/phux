//! Each verifier trusts only its immediate children. No recursive relay.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Read};
use std::path::Path;

use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

use super::{Counts, Report, SCHEMA, Signed, check_name, check_round, now};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    max_age_seconds: u64,
    children: Vec<Child>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Child {
    source: String,
    public_key: String,
}

type Pins = BTreeMap<String, VerifyingKey>;

pub(super) fn decode_key(pin: &str) -> Result<VerifyingKey, String> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(pin, &mut bytes).map_err(|_| "invalid pin")?;
    let key = VerifyingKey::from_bytes(&bytes).map_err(|_| "invalid Ed25519 key")?;
    if key.is_weak() {
        return Err("weak signing key".into());
    }
    Ok(key)
}

impl Policy {
    fn pins(self, parent: Option<(&str, &SigningKey)>) -> Result<Pins, String> {
        if self.max_age_seconds == 0 || self.children.is_empty() {
            return Err("policy requires a positive max age and at least one child".into());
        }
        let mut keys = BTreeSet::new();
        let mut pins = Pins::new();
        if let Some((_, signer)) = parent {
            keys.insert(signer.verifying_key().to_bytes());
        }
        for child in self.children {
            check_name(&child.source)?;
            let key = decode_key(&child.public_key)?;
            if !keys.insert(key.to_bytes()) {
                return Err("repeated signing key".into());
            }
            if parent.is_some_and(|(name, _)| name == child.source)
                || pins.insert(child.source, key).is_some()
            {
                return Err("repeated source".into());
            }
        }
        Ok(pins)
    }
}

fn add(a: u64, b: u64) -> Result<u64, String> {
    a.checked_add(b)
        .ok_or_else(|| "fleet count overflow".into())
}

#[derive(Serialize)]
pub(super) struct Aggregate {
    schema: &'static str,
    round: String,
    oldest_unix: u64,
    newest_unix: u64,
    leaves: u64,
    pub(super) partial: bool,
    missing: Vec<String>,
    degraded: Vec<String>,
    counts: Counts,
}

impl Aggregate {
    fn empty(round: &str) -> Self {
        Self {
            schema: "phux.fleet.verified/v1",
            round: round.into(),
            oldest_unix: u64::MAX,
            newest_unix: 0,
            leaves: 0,
            partial: false,
            missing: Vec::new(),
            degraded: Vec::new(),
            counts: Counts::default(),
        }
    }

    fn include(&mut self, row: Report) -> Result<(), String> {
        if row.schema != SCHEMA || row.round != self.round {
            return Err("wrong fleet schema or round".into());
        }
        if row.leaves == 0 || row.oldest_unix > row.newest_unix {
            return Err("invalid coverage or observation interval".into());
        }
        self.oldest_unix = self.oldest_unix.min(row.oldest_unix);
        self.newest_unix = self.newest_unix.max(row.newest_unix);
        self.leaves = add(self.leaves, row.leaves)?;
        if row.partial {
            self.degraded.push(row.source);
        }
        self.add_counts(&row.counts)
    }

    fn add_counts(&mut self, other: &Counts) -> Result<(), String> {
        let counts = &mut self.counts;
        counts.working = add(counts.working, other.working)?;
        counts.blocked = add(counts.blocked, other.blocked)?;
        counts.idle = add(counts.idle, other.idle)?;
        counts.done = add(counts.done, other.done)?;
        counts.unknown = add(counts.unknown, other.unknown)?;
        Ok(())
    }

    fn finish(mut self, pending: Pins, age: u64, clock: u64) -> Result<Self, String> {
        if self.leaves == 0 {
            return Err("no signed observations".into());
        }
        if self.newest_unix > clock || clock - self.oldest_unix > age {
            return Err("stale or future observation".into());
        }
        self.missing = pending.into_keys().collect();
        self.degraded.sort();
        self.partial = !self.missing.is_empty() || !self.degraded.is_empty();
        Ok(self)
    }

    pub(super) fn report(self, source: &str) -> Report {
        Report {
            schema: SCHEMA.into(),
            source: source.into(),
            round: self.round,
            oldest_unix: self.oldest_unix,
            newest_unix: self.newest_unix,
            leaves: self.leaves,
            partial: self.partial,
            counts: self.counts,
        }
    }
}

fn authenticate(line: &[u8], pending: &mut Pins) -> Result<Report, String> {
    let Signed { report, signature } =
        serde_json::from_slice(line).map_err(|_| "invalid fleet record")?;
    let key = pending
        .remove(&report.source)
        .ok_or("unknown or repeated source")?;
    let mut bytes = [0; 64];
    hex::decode_to_slice(signature, &mut bytes).map_err(|_| "invalid signature encoding")?;
    key.verify_strict(&report.payload()?, &Signature::from_bytes(&bytes))
        .map_err(|_| "invalid fleet signature")?;
    Ok(report)
}

fn load_policy(path: &Path) -> Result<Policy, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1_048_576 {
        return Err("policy exceeds 1 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "invalid fleet policy".into())
}

fn next_record(input: &mut impl BufRead, line: &mut Vec<u8>) -> Result<bool, String> {
    line.clear();
    let n = input
        .take(4097)
        .read_until(b'\n', line)
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(false);
    }
    if n > 4096 || !line.ends_with(b"\n") {
        return Err("oversized or unterminated fleet record".into());
    }
    Ok(true)
}

pub(super) fn read(
    path: &Path,
    round: &str,
    mut input: impl BufRead,
    parent: Option<(&str, &SigningKey)>,
) -> Result<Aggregate, String> {
    check_round(round)?;
    let policy = load_policy(path)?;
    let age = policy.max_age_seconds;
    let mut pending = policy.pins(parent)?;
    let mut aggregate = Aggregate::empty(round);
    let mut line = Vec::new();
    while next_record(&mut input, &mut line)? {
        aggregate.include(authenticate(&line, &mut pending)?)?;
    }
    aggregate.finish(pending, age, now()?)
}
