//! The tmd bundle (was `scripts/test_bundle_tmd.py` and `test_bundle_tmd_download.py`).

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use super::*;
use crate::process::{Output, RunError};

/// A runner that answers with a closure and records each command.
struct Script<F: FnMut(&Cmd) -> Result<Output, RunError>> {
    answer: F,
    calls: Vec<Cmd>,
}

impl<F: FnMut(&Cmd) -> Result<Output, RunError>> Runner for Script<F> {
    fn run(&mut self, cmd: &Cmd) -> Result<Output, RunError> {
        self.calls.push(cmd.clone());
        (self.answer)(cmd)
    }
}

fn script<F: FnMut(&Cmd) -> Result<Output, RunError>>(answer: F) -> Script<F> {
    Script {
        answer,
        calls: Vec::new(),
    }
}

/// Answers in order, as a `side_effect` list.
fn replies(
    mut list: Vec<Result<Output, RunError>>,
) -> Script<impl FnMut(&Cmd) -> Result<Output, RunError>> {
    list.reverse();
    script(move |_| list.pop().unwrap_or_else(|| Ok(Output::default())))
}

fn pins(data: &[u8]) -> Pins {
    Pins {
        source_sha256: sha256_hex(data),
        ..Pins::default()
    }
}

fn zig() -> String {
    zig_version(&crate::paths::repo()).unwrap()
}

fn status(code: i32) -> RunError {
    RunError::Status(Output {
        status: code,
        ..Output::default()
    })
}

fn timeout(seconds: u64) -> RunError {
    RunError::Timeout(std::time::Duration::from_secs(seconds))
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn binary_and_all_notices_are_bundled_without_archive_paths() {
    let data = fixture(false);
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    unpack(
        &data,
        &sha256_hex(&data),
        &root.join("bin"),
        &root.join("notices"),
    )
    .unwrap();
    assert_eq!(std::fs::read(root.join("bin/tmd")).unwrap(), b"tmd");
    assert_eq!(mode(&root.join("bin/tmd")), 0o755);
    for name in [
        "tmd-LICENSE.txt",
        "tmd-THIRD-PARTY-NOTICES.md",
        "tmd-VERSION.txt",
    ] {
        assert!(root.join("notices").join(name).is_file());
    }
    assert!(!root.join("ignored").exists());
}

#[test]
fn wrong_digest_or_symlink_fails_before_writing() {
    for symlink in [false, true] {
        let data = fixture(symlink);
        let digest = if symlink {
            sha256_hex(&data)
        } else {
            "0".repeat(64)
        };
        let root = tempfile::tempdir().unwrap();
        assert!(
            unpack(
                &data,
                &digest,
                &root.path().join("bin"),
                &root.path().join("notices")
            )
            .is_err()
        );
        assert!(!root.path().join("bin").exists());
    }
}

#[test]
fn every_desktop_target_is_pinned() {
    let hosts: Vec<_> = DIGESTS.iter().map(|(host, _)| *host).collect();
    assert_eq!(hosts, [("Linux", "aarch64"), ("Linux", "x86_64")]);
    let hex = |s: &str, n: usize| {
        s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    for (_, (_, digest)) in DIGESTS {
        assert!(hex(digest, 64));
    }
    assert!(hex(SOURCE_REV, 40));
    assert!(hex(SOURCE_SHA256, 64));
    assert_eq!(MACOS_TARGET, "aarch64-macos.14.0.0");
}

/// The mirror download: bounded, HTTPS-only, never retried, into the
/// package cache; writes the archive a mirror would.
fn assert_bounded_fetch(cmd: &Cmd) {
    let argv = &cmd.argv;
    let value = |flag: &str| argv[argv.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert_eq!(argv[..2], ["curl", "--disable"]);
    assert_eq!(argv[argv.len() - 2..], ["--", ARO_URL]);
    for (flag, wanted) in [
        ("--proto", "=https"),
        ("--proto-redir", "=https"),
        ("--connect-timeout", "20"),
        ("--max-time", "110"),
        ("--max-filesize", &MAX_ARCHIVE_SIZE.to_string()),
    ] {
        assert_eq!(value(flag), wanted);
    }
    for flag in ["--fail", "--silent", "--show-error", "--location"] {
        assert!(argv.iter().any(|a| a == flag));
    }
    assert!(!argv.iter().any(|a| a == "--retry"));
    assert_eq!(cmd.timeout, Some(std::time::Duration::from_secs(110)));
    let archive = std::path::PathBuf::from(value("--output"));
    let parts: Vec<_> = archive
        .iter()
        .rev()
        .take(3)
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        parts,
        [
            format!("{ARO_HASH}.tar.gz"),
            "p".to_owned(),
            "zig-global-cache".to_owned()
        ]
    );
    std::fs::write(&archive, b"original mirror archive").unwrap();
}

/// `zig build` in a fresh source tree against the seeded private cache;
/// writes the binary it would.
fn assert_compile(cmd: &Cmd) {
    let cache = std::path::PathBuf::from(cmd.env_value("ZIG_GLOBAL_CACHE_DIR").unwrap());
    assert_ne!(cache.to_str(), Some("/ambient/global"));
    let seeded = cache.join("p").join(format!("{ARO_HASH}.tar.gz"));
    assert_eq!(std::fs::read(seeded).unwrap(), b"original mirror archive");
    let cwd = cmd.cwd.clone().unwrap();
    assert_eq!(cwd.parent(), cache.parent());
    assert!(
        !cwd.join("zig-pkg").exists(),
        "only Zig may materialize a package"
    );
    assert_eq!(cmd.timeout, Some(std::time::Duration::from_secs(600)));
    let cache_dir = cache
        .parent()
        .unwrap()
        .join("zig-cache")
        .display()
        .to_string();
    let wanted = [
        "zig",
        "build",
        "--release=small",
        "-Dtarget=aarch64-macos.14.0.0",
        "--pkg-dir",
        "zig-pkg",
        "--cache-dir",
    ];
    assert_eq!(cmd.argv[..7], wanted);
    assert_eq!(cmd.argv[7..], [cache_dir]);
    let output = cwd.join("zig-out/bin/tmd");
    std::fs::create_dir_all(output.parent().unwrap()).unwrap();
    std::fs::write(output, b"compiled tmd").unwrap();
}

#[test]
fn macos_build_uses_verified_source_and_the_pinned_compiler_for_14() {
    let data = source_fixture();
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let mut untouched = replies(vec![]);
    let error = build_macos(
        &mut untouched,
        &Pins::default(),
        &data,
        &root.join("bin"),
        &root.join("notices"),
    );
    assert!(error.unwrap_err().to_string().contains("source checksum"));
    assert!(untouched.calls.is_empty());

    let mut stages: Vec<&str> = Vec::new();
    let version = zig();
    let mut run = script(|cmd: &Cmd| {
        if cmd.argv == ["zig", "version"] {
            assert_eq!(cmd.timeout, Some(std::time::Duration::from_secs(10)));
            return Ok(Output::ok(format!("{version}\n")));
        }
        assert!(cmd.check);
        if cmd.argv == ["curl", "--disable", "--version"] {
            assert_eq!(cmd.timeout, Some(std::time::Duration::from_secs(10)));
            assert!(cmd.capture);
            stages.push("curl-version");
            return Ok(Output::ok("curl 8.4.0 (test) libcurl/8.4.0\n"));
        }
        if cmd.argv[0] == "curl" {
            assert_eq!(stages, ["curl-version"]);
            assert_bounded_fetch(cmd);
            stages.push("seed");
            return Ok(Output::default());
        }
        assert_eq!(stages, ["curl-version", "seed"]);
        assert_compile(cmd);
        stages.push("compile");
        Ok(Output::default())
    });
    build_macos(
        &mut run,
        &pins(&data),
        &data,
        &root.join("bin"),
        &root.join("notices"),
    )
    .unwrap();
    drop(run);
    assert_eq!(
        std::fs::read(root.join("bin/tmd")).unwrap(),
        b"compiled tmd"
    );
    assert_eq!(mode(&root.join("bin/tmd")), 0o755);
    assert_eq!(stages, ["curl-version", "seed", "compile"]);
    assert_eq!(
        std::fs::read_to_string(root.join("notices/tmd-VERSION.txt")).unwrap(),
        format!(
            "tmd {VERSION}\nhttps://github.com/jtnk/tmd\nSource: {SOURCE_REV}\nSource SHA-256: {}\nZig: {version}\nTarget: aarch64-macos.14.0.0\n",
            sha256_hex(&data)
        )
    );
    assert_eq!(
        std::fs::read(root.join("notices/tmd-LICENSE.txt")).unwrap(),
        b"LICENSE"
    );
    assert_eq!(
        std::fs::read(root.join("notices/tmd-THIRD-PARTY-NOTICES.md")).unwrap(),
        b"THIRD_PARTY_NOTICES.md"
    );
}

fn assert_nothing_published(root: &Path) {
    assert!(!root.join("bin").exists());
    assert!(!root.join("notices").exists());
}

#[test]
fn failed_mirror_fetch_never_compiles_or_publishes() {
    let data = source_fixture();
    for failure in [status(63), timeout(110)] {
        let root = tempfile::tempdir().unwrap();
        let mut run = replies(vec![
            Ok(Output::ok(format!("{}\n", zig()))),
            Ok(Output::ok("curl 8.4.0\n")),
            Err(failure),
        ]);
        assert!(
            build_macos(
                &mut run,
                &pins(&data),
                &data,
                &root.path().join("bin"),
                &root.path().join("notices")
            )
            .is_err()
        );
        assert_eq!(run.calls.len(), 3);
        assert_nothing_published(root.path());
    }
}

#[test]
fn wrong_compiler_never_fetches_or_publishes() {
    let root = tempfile::tempdir().unwrap();
    let data = source_fixture();
    let mut run = script(|_: &Cmd| Ok(Output::ok("0.0.0\n")));
    let error = build_macos(
        &mut run,
        &pins(&data),
        &data,
        &root.path().join("bin"),
        &root.path().join("notices"),
    );
    assert!(error.unwrap_err().to_string().contains("repository's Zig"));
    assert_eq!(run.calls.len(), 1);
    assert_nothing_published(root.path());
}

/// The zig and mirror answers before `zig build`: `seed_aro_cache` succeeds.
fn seeded(then: RunError) -> Vec<Result<Output, RunError>> {
    vec![
        Ok(Output::ok(format!("{}\n", zig()))),
        Ok(Output::ok("curl 8.4.0\n")),
        Ok(Output::default()),
        Err(then),
    ]
}

#[test]
fn failed_build_or_hash_verification_never_publishes() {
    let data = source_fixture();
    for failure in [status(1), timeout(600)] {
        let root = tempfile::tempdir().unwrap();
        let mut run = replies(seeded(failure));
        // The fake curl writes nothing; a seeded archive must exist.
        let mut wrapped = script(|cmd: &Cmd| {
            if cmd.argv[0] == "curl" && cmd.argv.len() > 3 {
                let at = cmd.argv.iter().position(|a| a == "--output").unwrap();
                std::fs::write(&cmd.argv[at + 1], b"x").unwrap();
            }
            run.run(cmd)
        });
        assert!(
            build_macos(
                &mut wrapped,
                &pins(&data),
                &data,
                &root.path().join("bin"),
                &root.path().join("notices")
            )
            .is_err()
        );
        assert_eq!(wrapped.calls.last().unwrap().argv[..2], ["zig", "build"]);
        assert_nothing_published(root.path());
    }
}

#[test]
fn oversized_mirror_never_compiles_or_publishes() {
    let root = tempfile::tempdir().unwrap();
    let data = source_fixture();
    let version = zig();
    let mut run = script(|cmd: &Cmd| {
        if cmd.argv == ["zig", "version"] {
            return Ok(Output::ok(format!("{version}\n")));
        }
        if cmd.argv.iter().any(|a| a == "--version") {
            return Ok(Output::ok("curl 8.4.0\n"));
        }
        let at = cmd.argv.iter().position(|a| a == "--output").unwrap();
        std::fs::write(&cmd.argv[at + 1], b"oversized").unwrap();
        Ok(Output::default())
    });
    let pins = Pins {
        max_archive_size: 3,
        ..pins(&data)
    };
    let error = build_macos(
        &mut run,
        &pins,
        &data,
        &root.path().join("bin"),
        &root.path().join("notices"),
    );
    assert!(error.unwrap_err().to_string().contains("size limit"));
    assert!(!run.calls.iter().any(|c| c.argv[..2] == ["zig", "build"]));
    assert_nothing_published(root.path());
}

#[test]
fn old_curl_never_builds_or_publishes() {
    let data = source_fixture();
    let root = tempfile::tempdir().unwrap();
    let mut run = replies(vec![
        Ok(Output::ok(format!("{}\n", zig()))),
        Ok(Output::ok("curl 8.3.0\n")),
    ]);
    let error = build_macos(
        &mut run,
        &pins(&data),
        &data,
        &root.path().join("bin"),
        &root.path().join("notices"),
    );
    assert!(error.unwrap_err().to_string().contains("curl >= 8.4.0"));
    assert_eq!(run.calls.len(), 2);
    assert_nothing_published(root.path());
}

/// `bundle` on Apple silicon with the download and build replaced.
fn darwin(
    run: &mut dyn Runner,
    binaries: &Path,
    notices: &Path,
    built: &mut Vec<(Vec<u8>, std::path::PathBuf, std::path::PathBuf)>,
) -> Result<()> {
    let mut download = |_: &str| Ok(b"verified by build_macos".to_vec());
    let mut compile = |data: &[u8], bins: &Path, notes: &Path| {
        built.push((data.to_vec(), bins.to_path_buf(), notes.to_path_buf()));
        Ok(())
    };
    let mut host = Host {
        platform: ("Darwin".into(), "arm64".into()),
        download: &mut download,
        build_macos: &mut compile,
        run,
    };
    bundle(&mut host, binaries, notices)
}

#[test]
fn main_requires_version_and_real_plain_markdown_output() {
    for (version, rendered, error, calls) in [
        ("tmd 0.2.0\n", "Whisk until smooth.\n", None, 2),
        (
            "tmd 0.0.0\n",
            "Whisk until smooth.\n",
            Some("version mismatch"),
            1,
        ),
        (
            "tmd 0.2.0\n",
            "Whisk until **smooth**.\n",
            Some("cannot render"),
            2,
        ),
        ("tmd 0.2.0\n", "", Some("cannot render"), 2),
    ] {
        // bundle resolves the executable directory, including macOS's
        // /var -> /private/var temporary-directory alias.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut run = replies(vec![Ok(Output::ok(version)), Ok(Output::ok(rendered))]);
        let mut built = Vec::new();
        let result = darwin(
            &mut run,
            &root.join("bin"),
            &root.join("notices"),
            &mut built,
        );
        match error {
            Some(error) => assert!(result.unwrap_err().to_string().contains(error)),
            None => result.unwrap(),
        }
        assert_eq!(built.len(), 1);
        assert_eq!(run.calls.len(), calls);
        let binary = root.join("bin/tmd").display().to_string();
        assert_eq!(run.calls[0].argv, [binary.as_str(), "--version"]);
        assert!(
            run.calls
                .iter()
                .all(|c| c.timeout == Some(std::time::Duration::from_secs(5)))
        );
        if calls == 2 {
            assert_eq!(
                run.calls[1].argv,
                [
                    binary.as_str(),
                    "--print",
                    "--no-images",
                    "--plain-headings",
                    "--width",
                    "60"
                ]
            );
            assert!(
                run.calls[1]
                    .input
                    .as_deref()
                    .unwrap()
                    .contains("**smooth**")
            );
        }
    }
}

#[test]
fn main_probes_the_canonical_binary_through_a_directory_alias() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    assert_ne!(alias, alias.canonicalize().unwrap());
    let mut run = replies(vec![
        Ok(Output::ok(format!("tmd {VERSION}\n"))),
        Ok(Output::ok("Whisk until smooth.\n")),
    ]);
    let mut built = Vec::new();
    darwin(
        &mut run,
        &alias.join("bin"),
        &alias.join("notices"),
        &mut built,
    )
    .unwrap();
    assert_eq!(
        built,
        [(
            b"verified by build_macos".to_vec(),
            root.join("bin"),
            alias.join("notices")
        )]
    );
    let binary = root.join("bin/tmd").display().to_string();
    assert_eq!(run.calls.len(), 2);
    assert_eq!(run.calls[0].argv, [binary.as_str(), "--version"]);
    assert_eq!(
        run.calls[1].argv,
        [
            binary.as_str(),
            "--print",
            "--no-images",
            "--plain-headings",
            "--width",
            "60"
        ]
    );
    for call in &run.calls {
        assert!(call.check && call.capture);
        assert_eq!(call.timeout, Some(std::time::Duration::from_secs(5)));
    }
    assert!(
        run.calls[1]
            .input
            .as_deref()
            .unwrap()
            .contains("**smooth**")
    );
}

#[test]
fn packaging_and_inside_out_signing_include_the_helper() {
    let package = include_str!("../package.rs");
    assert_eq!(package.matches("crate::tmd::main(").count(), 1);
    assert_eq!(package.matches("bundle_tmd(").count(), 3);
    let signing =
        std::fs::read_to_string(crate::paths::repo().join("packaging/sign-macos-desktop.sh"))
            .unwrap();
    assert!(
        signing.find("for helper in phux tmd").unwrap()
            < signing.find("--timestamp \"$app\"").unwrap()
    );
}

#[test]
fn bootstrap_preserves_the_official_aro_package_identity() {
    let manifest =
        std::fs::read_to_string(crate::paths::repo().join("dev/zig-mirrors/build.zig.zon"))
            .unwrap();
    assert!(manifest.contains(
        "https://deps.files.ghostty.org/aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b.tar.gz"
    ));
    assert!(
        manifest.contains(" .hash = \"aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa\"")
    );
    let quoted = |key: &str| -> Vec<String> {
        manifest
            .lines()
            .filter_map(|line| {
                let rest = line
                    .trim_start()
                    .strip_prefix(key)?
                    .trim_start()
                    .strip_prefix('=')?
                    .trim_start();
                Some(rest.strip_prefix('"')?.split('"').next()?.to_owned())
            })
            .collect()
    };
    assert_eq!(quoted(".url"), [ARO_URL]);
    assert_eq!(quoted(".hash"), [ARO_HASH]);
    assert_eq!(MAX_ARCHIVE_SIZE, 64 * 1024 * 1024);
}

mod fixtures;
mod mirror;

use fixtures::{fixture, source_fixture};
