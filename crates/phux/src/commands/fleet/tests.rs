use super::*;
use serde_json::json;

const ROUND: &str = "0123456789abcdef0123456789abcdef";
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn key(id: u8) -> SigningKey {
    SigningKey::from_bytes(&[id; 32])
}

fn policy(children: &[(&str, u8)]) -> io::Result<tempfile::NamedTempFile> {
    let file = tempfile::NamedTempFile::new()?;
    let pins = children.iter().map(|(name,id)| {
        json!({"source":name,"public_key":hex::encode(key(*id).verifying_key().as_bytes())})
    }).collect::<Vec<_>>();
    std::fs::write(
        file.path(),
        json!({"max_age_seconds":600,"children":pins}).to_string(),
    )?;
    Ok(file)
}

fn line(report: Report, id: u8) -> TestResult<String> {
    Ok(serde_json::to_string(&report.sign(&key(id))?)? + "\n")
}

fn leaf(name: &str, working: u64, time: u64) -> Report {
    Report {
        schema: SCHEMA.into(),
        source: name.into(),
        round: ROUND.into(),
        oldest_unix: time,
        newest_unix: time,
        leaves: 1,
        partial: false,
        counts: Counts {
            working,
            ..Counts::default()
        },
    }
}

#[test]
fn missing_branch_survives_resigning_with_original_observation_time() -> TestResult {
    let time = now()? - 120;
    let input = line(leaf("a", 4, time), 1)?;
    let west = policy(&[("a", 1), ("b", 2)])?;
    let signer = key(3);
    let summary = reduce::read(
        west.path(),
        ROUND,
        input.as_bytes(),
        Some(("west", &signer)),
    )?;
    let json = serde_json::to_value(&summary)?;
    assert_eq!(json["missing"], json!(["b"]));
    let combined = line(summary.report("west"), 3)? + &line(leaf("east", 5, time + 60), 4)?;
    let root = policy(&[("west", 3), ("east", 4)])?;
    let result = reduce::read(root.path(), ROUND, combined.as_bytes(), None)?;
    assert!(result.partial);
    let report = result.report("root");
    assert_eq!(report.counts.working, 9);
    assert_eq!(report.leaves, 2);
    assert_eq!(report.oldest_unix, time);
    Ok(())
}

#[test]
fn rejects_wrong_signer_tampering_replays_and_invalid_frames() -> TestResult {
    let time = now()?;
    let valid = line(leaf("a", 4, time), 1)?;
    let pins = policy(&[("a", 1)])?;
    for invalid in [
        String::new(),
        "x".repeat(4097),
        valid.trim().into(),
        valid.clone() + &valid,
        valid.replace("\"working\":4", "\"working\":5"),
        line(leaf("a", 4, time), 2)?,
        line(leaf("b", 4, time), 1)?,
        line(leaf("a", 4, time - 601), 1)?,
        line(leaf("a", 4, time + 600), 1)?,
    ] {
        assert!(reduce::read(pins.path(), ROUND, invalid.as_bytes(), None).is_err());
    }
    assert!(reduce::read(pins.path(), "a".repeat(32).as_str(), valid.as_bytes(), None).is_err());
    Ok(())
}

#[test]
fn rejects_double_pins_self_trust_and_overflow() -> TestResult {
    let time = now()?;
    let input = line(leaf("a", u64::MAX, time), 1)?;
    for children in [[("a", 1), ("b", 1)], [("a", 1), ("a", 2)]] {
        assert!(reduce::read(policy(&children)?.path(), ROUND, input.as_bytes(), None).is_err());
    }
    let pins = policy(&[("a", 1), ("b", 2)])?;
    assert!(
        reduce::read(
            pins.path(),
            ROUND,
            input.as_bytes(),
            Some(("parent", &key(1)))
        )
        .is_err()
    );
    let combined = input + &line(leaf("b", 1, time), 2)?;
    assert!(reduce::read(pins.path(), ROUND, combined.as_bytes(), None).is_err());
    Ok(())
}
