//! Frozen audit records: what an already-released server signed.
//!
//! A log is never rewritten, so every later image must read these and still
//! verify them. The fixture holds the public half of a throwaway key whose
//! private half was never kept, so blessing a new field also needs records
//! signed again with another one.

use serde::{Deserialize, Serialize};

use super::*;

#[derive(Serialize, Deserialize)]
struct Log {
    public_key: String,
    records: Vec<AuditRecord>,
}

/// Read `bytes` as a log directory, requiring its chain and signatures.
fn verified(bytes: &[u8]) -> Result<Value, String> {
    let text = |error: std::io::Error| error.to_string();
    let log: Log = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let dir = tempfile::tempdir().map_err(text)?;
    let mut lines = Vec::new();
    for record in &log.records {
        serde_json::to_writer(&mut lines, record).map_err(|error| error.to_string())?;
        lines.push(b'\n');
    }
    std::fs::write(dir.path().join(LOG_FILE), lines).map_err(text)?;
    std::fs::write(dir.path().join(PUBLIC_KEY_FILE), &log.public_key).map_err(text)?;
    let report = verify_dir(dir.path()).map_err(text)?;
    if let Some(failure) = report.failure {
        return Err(format!("seq {:?}: {}", failure.seq, failure.reason));
    }
    serde_json::to_value(log).map_err(|error| error.to_string())
}

#[test]
fn released_records_read_back_and_still_verify() {
    phux_frozen::custom_json("audit-log", verified)
        // A null is part of what was signed.
        .may_be_absent(&["records.detail.alpha.a"])
        .check();
}
