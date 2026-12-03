//! Grep caps, default excludes, and context.

#![allow(clippy::unwrap_used)]

use std::fs;

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};

use super::cas::Fixture;

fn grep(
    fix: &Fixture,
    prefix: &str,
    pattern: &str,
    fixed: bool,
    context: u32,
    max_matches: u32,
    all: bool,
) -> ShareAnswer {
    fix.run(
        "owner",
        ShareRequest::Grep {
            prefix: prefix.to_owned(),
            pattern: pattern.to_owned(),
            fixed,
            context,
            max_matches,
            all,
        },
    )
}

#[test]
fn grep_caps_and_skips_the_default_names() {
    let fix = Fixture::new();
    fs::create_dir_all(fix.root.join("src")).unwrap();
    fs::write(fix.root.join("src/a.txt"), b"keep alpha\nkeep beta\n").unwrap();
    fs::create_dir_all(fix.root.join("node_modules/pkg")).unwrap();
    fs::write(fix.root.join("node_modules/pkg/a.txt"), b"keep hidden\n").unwrap();
    fs::create_dir_all(fix.root.join(".git")).unwrap();
    fs::write(fix.root.join(".git/config"), b"keep git\n").unwrap();
    fs::create_dir_all(fix.root.join("target")).unwrap();
    fs::write(fix.root.join("target/out"), b"keep target\n").unwrap();
    fs::create_dir_all(fix.root.join(".venv")).unwrap();
    fs::write(fix.root.join(".venv/py"), b"keep venv\n").unwrap();
    fs::write(fix.root.join(".env"), b"keep secret\n").unwrap();
    let big = fix.root.join("src/big.bin");
    let mut bytes = vec![b'x'; (8 * 1024 * 1024) + 8];
    bytes.extend(b"\nkeep huge\n");
    fs::write(&big, bytes).unwrap();

    match grep(&fix, "", "keep", true, 0, 0, false) {
        ShareAnswer::Grep { matches, truncated } => {
            assert!(!truncated, "{matches:?}");
            let paths: Vec<_> = matches.iter().map(|hit| hit.path.as_str()).collect();
            assert_eq!(paths, ["src/a.txt", "src/a.txt"], "{paths:?}");
        }
        other => panic!("{other:?}"),
    }

    match grep(&fix, "src", "keep", true, 0, 1, false) {
        ShareAnswer::Grep {
            matches,
            truncated: true,
        } => assert_eq!(matches.len(), 1),
        other => panic!("{other:?}"),
    }

    let wide = "keep ".to_owned() + &"y".repeat(2000);
    fs::write(
        fix.root.join("src/wide.txt"),
        format!("{wide}\n").repeat(800),
    )
    .unwrap();
    match grep(&fix, "src/wide.txt", "keep", true, 0, 10_000, false) {
        ShareAnswer::Grep {
            matches,
            truncated: true,
        } => {
            let bytes: usize = matches
                .iter()
                .map(|hit| hit.path.len() + hit.text.len())
                .sum();
            assert!(bytes <= 1024 * 1024, "{bytes}");
            assert!(!matches.is_empty());
        }
        other => panic!("{other:?}"),
    }

    match grep(&fix, "", "keep huge", true, 0, 0, false) {
        ShareAnswer::Grep { matches, .. } => assert!(matches.is_empty(), "{matches:?}"),
        other => panic!("{other:?}"),
    }
    match grep(&fix, "src/big.bin", "keep huge", true, 0, 0, true) {
        ShareAnswer::Grep { matches, truncated } => {
            assert!(!truncated);
            assert_eq!(matches.len(), 1, "{matches:?}");
            assert_eq!(matches[0].text, "keep huge");
        }
        other => panic!("{other:?}"),
    }

    let bad = grep(&fix, "", "(", false, 0, 0, false);
    assert!(matches!(
        bad,
        ShareAnswer::Error {
            code: ShareCode::InvalidPattern,
            ..
        }
    ));

    match grep(&fix, "src/a.txt", "beta", true, 1, 0, false) {
        ShareAnswer::Grep { matches, .. } => {
            assert_eq!(matches.len(), 1, "{matches:?}");
            assert_eq!(matches[0].line, 2);
            assert_eq!(matches[0].text, "keep alpha\nkeep beta");
        }
        other => panic!("{other:?}"),
    }
}
