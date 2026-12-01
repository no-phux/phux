//! Paths that must not leave the share.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};

use super::cas::{Fixture, write_req};

#[test]
fn paths_that_leave_the_share_are_refused() {
    let fix = Fixture::new();
    let outside = fix.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"secret").unwrap();
    symlink(&outside, fix.root.join("link")).unwrap();
    fs::create_dir(fix.root.join("real")).unwrap();
    symlink(outside.join("secret"), fix.root.join("real/link")).unwrap();
    fix.run("owner", write_req("note", b"safe", Some(0), None));

    let bad = [
        "../outside/secret",
        "/etc/passwd",
        "a/../../outside/secret",
        "a//b",
        "a/./b",
        ".git/config",
        ".GIT/config",
        "git~1/config",
        ".phux-share/x",
        ".PHUX-SHARE/x",
        "dir/.phux-tmp-1",
        "link/secret",
        "real/link",
    ];
    for path in bad {
        for request in [
            write_req(path, b"nope", None, None),
            ShareRequest::Edit {
                path: path.to_owned(),
                old: b"a".to_vec(),
                new: b"b".to_vec(),
                base_rev: None,
            },
            ShareRequest::Rm {
                path: path.to_owned(),
                base_rev: None,
            },
            ShareRequest::Mv {
                from: path.to_owned(),
                to: "dest".to_owned(),
                from_rev: None,
                to_rev: None,
            },
            ShareRequest::Mv {
                from: "note".to_owned(),
                to: path.to_owned(),
                from_rev: None,
                to_rev: None,
            },
            ShareRequest::Grep {
                prefix: path.to_owned(),
                pattern: "x".to_owned(),
                fixed: true,
                context: 0,
                max_matches: 0,
                all: false,
            },
        ] {
            let answer = fix.run("owner", request);
            assert!(
                matches!(
                    answer,
                    ShareAnswer::Error {
                        code: ShareCode::InvalidPath | ShareCode::Forbidden | ShareCode::NotFound,
                        ..
                    }
                ),
                "{path}: {answer:?}"
            );
        }
    }
    assert_eq!(fs::read(outside.join("secret")).unwrap(), b"secret");
    assert!(!outside.join("nope").exists());
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"safe");
}
