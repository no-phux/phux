//! Forward the next-channel identity into the binary.
//!
//! Stable builds leave `PHUX_VERSION_LABEL` equal to the crate version.
//! The next workflow sets `PHUX_BUILD_CHANNEL=next` and
//! `PHUX_BUILD_SHA` to the git SHA so `--version` and `phux update --check`
//! can tell a next install from the last stable Cargo version.
//!
//! It also generates the bundled distro and plugin file table
//! (`commands/config/bundled.rs`) by walking those directories, so a new
//! integration template ships without a code change.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Repo-relative directories compiled into the binary for `phux config distro`.
const BUNDLED_UNITS: &[&str] = &[
    "distros/starter",
    "plugins/agent-stats",
    "plugins/agent-tools",
    "plugins/continuum",
    "plugins/usage",
];

fn main() {
    bundle_files();
    println!("cargo:rerun-if-env-changed=PHUX_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=PHUX_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| String::from("0.0.0"));
    let channel = std::env::var("PHUX_BUILD_CHANNEL").unwrap_or_default();
    let sha = std::env::var("PHUX_BUILD_SHA").unwrap_or_default();

    let label = if channel == "next" && is_git_sha(&sha) {
        let short = &sha[..7];
        println!("cargo:rustc-env=PHUX_BUILD_CHANNEL=next");
        println!("cargo:rustc-env=PHUX_BUILD_SHA={sha}");
        format!("{pkg}+next.{short}")
    } else {
        println!("cargo:rustc-env=PHUX_BUILD_CHANNEL=stable");
        pkg
    };
    println!("cargo:rustc-env=PHUX_VERSION_LABEL={label}");
}

fn is_git_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Write `$OUT_DIR/bundled_files.rs`: every shipped file under
/// [`BUNDLED_UNITS`] (dotfiles, `__pycache__` and `test_*` excepted), sorted,
/// as `(repo-relative path, include_str!(absolute path))`.
fn bundle_files() {
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
        return;
    };
    let repo = manifest_dir.join("../..");
    let mut files = Vec::new();
    for unit in BUNDLED_UNITS {
        let dir = repo.join(unit);
        println!("cargo::rerun-if-changed={}", dir.display());
        walk(&repo, &dir, &mut files);
    }
    files.sort();
    let mut out = String::from("&[\n");
    for rel in &files {
        let abs = repo.join(rel);
        let _ = writeln!(
            out,
            "    ({rel:?}, include_str!({:?})),",
            abs.display().to_string()
        );
    }
    out.push_str("]\n");
    let Some(out_dir) = std::env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    if let Err(err) = std::fs::write(out_dir.join("bundled_files.rs"), out) {
        println!("cargo::error=could not write bundled_files.rs: {err}");
    }
}

fn walk(repo: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        println!(
            "cargo::error=could not read bundled directory {}",
            dir.display()
        );
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "__pycache__" || name.starts_with("test_") {
            continue;
        }
        if path.is_dir() {
            walk(repo, &path, out);
        } else if let Ok(rel) = path.strip_prefix(repo) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}
