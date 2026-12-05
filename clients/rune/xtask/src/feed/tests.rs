//! The feed's release rules (was `scripts/test_feed.py`).

use super::*;

const CARGO: &str = "name = \"phux-rune\"\nversion = \"0.1.0-alpha.8\"\n";
const NOTES: &str = "**Phux Rune 0.1.0-alpha.8**: words.\n";

fn run_with(args: &[&str], stdin: &str) -> (Result<u8>, String) {
    let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let mut out = Vec::new();
    let result = run(&args, &mut stdin.as_bytes(), &mut out);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn a_release_sorts_after_its_alphas() {
    let tags = ["rune-v0.1.0-alpha.7", "rune-v0.1.0", "rune-v0.1.0-alpha.10"];
    assert_eq!(newest(&tags).unwrap(), "rune-v0.1.0");
}

#[test]
fn alphas_sort_as_numbers() {
    let tags = [
        "rune-v0.1.0-alpha.9",
        "rune-v0.1.0-alpha.10",
        "rune-v0.1.0-alpha.2",
    ];
    assert_eq!(newest(&tags).unwrap(), "rune-v0.1.0-alpha.10");
}

#[test]
fn the_next_alpha_beats_the_last_release() {
    let tags = ["rune-v0.1.0", "rune-v0.1.1-alpha.1", "rune-v0.1.0-alpha.3"];
    assert_eq!(newest(&tags).unwrap(), "rune-v0.1.1-alpha.1");
}

#[test]
fn numbers_are_not_compared_as_text() {
    assert_eq!(
        newest(&["rune-v0.9.0", "rune-v0.10.0"]).unwrap(),
        "rune-v0.10.0"
    );
}

#[test]
fn other_products_are_ignored() {
    let tags = [
        "desktop-v9.0.0",
        "v9.0.0",
        "next",
        "channels",
        "rune-v0.1.0",
    ];
    assert_eq!(newest(&tags).unwrap(), "rune-v0.1.0");
}

#[test]
fn a_tag_clients_would_refuse_fails() {
    for suspect in [
        "rune-v0.1.0-beta.1",
        "rune-v0.1",
        "rune-v01.0.0",
        "rune-v0.1.0-alpha.01",
    ] {
        let error = newest(&["rune-v0.1.0", suspect]).unwrap_err();
        assert!(error.to_string().contains("order"), "{suspect}: {error}");
    }
}

#[test]
fn no_tag_fails() {
    assert!(newest(&["v1.0.0"]).is_err());
}

#[test]
fn a_matching_tag_passes() {
    assert!(preflight("rune-v0.1.0-alpha.8", CARGO, NOTES).is_empty());
}

#[test]
fn the_manifest_must_match() {
    let problems = preflight("rune-v0.1.0-alpha.9", CARGO, "**Phux Rune 0.1.0-alpha.9**");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("Cargo.toml"));
}

#[test]
fn the_notes_must_name_the_tag() {
    let problems = preflight("rune-v0.1.0-alpha.8", CARGO, "**Phux Rune 0.1.0-alpha.7**");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("RELEASE_NOTES"));
}

#[test]
fn a_longer_version_does_not_satisfy_the_header() {
    assert!(!preflight("rune-v0.1.0-alpha.8", CARGO, "**Phux Rune 0.1.0-alpha.80**").is_empty());
}

#[test]
fn a_beta_tag_never_builds() {
    let manifest = "version = \"0.1.0-beta.1\"\n";
    let problems = preflight("rune-v0.1.0-beta.1", manifest, "**Phux Rune 0.1.0-beta.1**");
    assert!(problems[0].contains("clients refuse"));
}

#[test]
fn an_alpha_is_a_prerelease() {
    assert_eq!(
        release_flags("0.1.0-alpha.8").unwrap(),
        ["--title", "Phux Rune 0.1.0-alpha.8 (alpha)", "--prerelease"]
    );
}

#[test]
fn a_release_is_not() {
    assert_eq!(
        release_flags("0.1.0").unwrap(),
        ["--title", "Phux Rune 0.1.0"]
    );
}

#[test]
fn the_feed_reads_the_sidecars() {
    let dist = tempfile::tempdir().unwrap();
    for (_, suffix) in ARCHIVES {
        let name = format!("phux-rune-0.1.0-{suffix}");
        std::fs::write(dist.path().join(&name), b"four").unwrap();
        let sidecar = format!("{}  {name}\n", "a".repeat(64));
        std::fs::write(dist.path().join(format!("{name}.sha256")), sidecar).unwrap();
    }
    let source = dist.path().join("lib.rs");
    std::fs::write(
        &source,
        "PROTOCOL_VERSION: Version = Version {\n major: 3,\n minor: 4,\n",
    )
    .unwrap();
    let dist_arg = dist.path().to_str().unwrap();
    let (result, output) = run_with(
        &["build", "0.1.0", "abc", dist_arg, source.to_str().unwrap()],
        "",
    );
    assert_eq!(result.unwrap(), 0);
    let document: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(document["protocol"], "3.4");
    let targets = &document["targets"];
    assert_eq!(targets["aarch64-apple-darwin"]["size"], 4);
    assert_eq!(
        targets["x86_64-unknown-linux-gnu"]["sha256"],
        "a".repeat(64)
    );
    assert_eq!(targets["aarch64-unknown-linux-gnu"]["size"], 4);
}

#[test]
fn newest_reads_stdin_and_a_suspect_tag_exits_nonzero() {
    let (good, output) = run_with(&["newest"], "rune-v0.1.0-alpha.7\nrune-v0.1.0\n");
    assert_eq!(good.unwrap(), 0);
    assert_eq!(output.trim(), "rune-v0.1.0");
    let (bad, _) = run_with(&["newest"], "rune-v0.1.0-beta.1\n");
    assert!(bad.is_err());
}
