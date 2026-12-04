//! The aro mirror seed: its pins, the curl floor and the size bound.

use super::*;

#[test]
fn unexpected_mirror_or_package_paths_are_rejected_before_download() {
    let cases = [
        ("url", ARO_URL.replace("https:", "http:")),
        (
            "url",
            ARO_URL.replace("deps.files.ghostty.org", "example.com"),
        ),
        ("url", format!("{ARO_URL}?redirect=1")),
        ("url", ARO_URL.replace("/aro-", "/../aro-")),
        ("hash", format!("../{ARO_HASH}")),
        ("hash", format!("/{ARO_HASH}")),
        ("hash", format!("{ARO_HASH}/child")),
        ("hash", ARO_HASH[..ARO_HASH.len() - 1].to_owned()),
    ];
    for (name, value) in cases {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("global");
        let mut pins = Pins::default();
        if name == "url" {
            pins.aro_url = value;
        } else {
            pins.aro_hash = value;
        }
        let mut run = replies(vec![]);
        assert!(
            seed_aro_cache(&mut run, &pins, &cache)
                .unwrap_err()
                .to_string()
                .contains("invalid aro")
        );
        assert!(run.calls.is_empty());
        assert!(!cache.exists());
    }
}

#[test]
fn curl_version_floor_for_bounded_unknown_length_transfers() {
    for version in ["8.4.0", "8.4.1", "8.10.0", "9.0.0"] {
        let mut run = replies(vec![Ok(Output::ok(format!(
            "curl {version} (test) libcurl/{version}\n"
        )))]);
        require_bounded_curl(&mut run).unwrap();
        assert_eq!(
            run.calls,
            [Cmd::new(&["curl", "--disable", "--version"])
                .check()
                .capture()
                .timeout(10)]
        );
    }
}

#[test]
fn old_malformed_or_timed_out_curl_never_downloads_unknown_length_response() {
    let mut failures: Vec<Result<Output, RunError>> = [
        "curl 8.3.0\n",
        "curl 7.88.1\n",
        "",
        "not curl\n",
        "curl 8.4\n",
        "curl 8.4.0-DEV\n",
        "curl 8.4.0/invalid\n",
    ]
    .into_iter()
    .map(|text| Ok(Output::ok(text)))
    .collect();
    failures.push(Err(timeout(10)));
    failures.push(Err(status(1)));
    for failure in failures {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("global");
        let mut run = replies(vec![failure]);
        assert!(seed_aro_cache(&mut run, &Pins::default(), &cache).is_err());
        assert_eq!(
            run.calls.len(),
            1,
            "no unknown-length transfer before the version gate"
        );
        assert_eq!(run.calls[0].argv, ["curl", "--disable", "--version"]);
        assert!(!cache.exists());
    }
}

#[test]
fn mirror_size_bound_includes_exact_limit_and_rejects_overflow() {
    for size in [3usize, 4] {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("global");
        let mut run = script(|cmd: &Cmd| {
            if cmd.argv.iter().any(|a| a == "--version") {
                return Ok(Output::ok("curl 8.4.0\n"));
            }
            let at = cmd.argv.iter().position(|a| a == "--output").unwrap();
            std::fs::write(&cmd.argv[at + 1], vec![b'x'; size]).unwrap();
            Ok(Output::default())
        });
        let pins = Pins {
            max_archive_size: 3,
            ..Pins::default()
        };
        let result = seed_aro_cache(&mut run, &pins, &cache);
        if size == 3 {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().to_string().contains("size limit"));
        }
        let listed: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(listed, [cache.join("p")]);
    }
}
