//! The simulator publishes only the receipt for the journey it completed.
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

use super::lane::is_uuid;

pub(super) const SESSION: &str = "blood-ios-native";
#[rustfmt::skip]
pub(super) const INPUT_CONTRACTS: [&str; 25] = [
    "field-editing", "rejected-edit", "composition-revision", "raw-composition", "raw-return", "hangul",
    "raw-replacement", "raw-cursor", "hardware-routing", "shifted-symbols", "held-key", "directional-selection", "dismissal",
    "document-change-while-ending",
    "frames-in-order",
    "haptics-prepared-and-ordered", "pairing-import", "pairing-confirmation", "pairing-save-retry",
    "pairing-cancelled-identity", "tailnet-account", "tailnet-errors", "tailnet-import",
    "earlier-app-scenes", "earlier-app-hosts",
];

pub(super) fn validate_report(
    report: &Value,
    pid: u32,
    transport: &str,
    resumed: bool,
    line_two: bool,
) -> Result<()> {
    let key = report["key_id"]
        .as_str()
        .filter(|k| is_uuid(k))
        .context("missing identity")?;
    let proof = if line_two {
        let proof = &report["proof"];
        let marker = proof["marker"]
            .as_str()
            .and_then(|s| s.strip_prefix('B'))
            .context("missing shell answer")?;
        ensure!(
            marker.len() == 8 && marker.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid shell answer"
        );
        let older = proof["older"]
            .as_str()
            .and_then(|s| s.parse::<u32>().ok())
            .context("missing scroll result")?;
        ensure!((1..200).contains(&older), "invalid scroll result");
        json!({"marker": format!("B{marker}"), "older": older.to_string()})
    } else {
        json!({"upgrade": "2.0"})
    };
    let expected = json!({"schema":1, "session":SESSION, "pid":pid, "key_id":key,
        "transport":transport, "resumed_identity":resumed, "input_contracts":INPUT_CONTRACTS,
        "proof":proof});
    ensure!(report == &expected, "invalid Blood qualification receipt");
    Ok(())
}
