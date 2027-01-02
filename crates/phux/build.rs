//! Generates the bundled distro and plugin file table
//! (`commands/config/bundled.rs`) by walking those directories, so a new
//! integration template ships without a code change.

use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

/// Repo-relative directories compiled into the binary for `phux config distro`.
const BUNDLED_UNITS: &[&str] = &[
    "distros/starter",
    "plugins/agent-stats",
    "plugins/agent-tools",
    "plugins/browser",
    "plugins/continuum",
    "plugins/host-stats",
    "plugins/teleport",
    "plugins/usage",
];

fn main() {
    bundle_files();
    bundle_blood_client();
    bundle_web_page();
}

/// What each carried file begins with. tools/src/blood/carried.ts looks for it in the built phux.
const CLIENT: &[u8; 32] = b"phux carries its Blood UI here:\n";
const PAGE: &[u8; 32] = b"phux carries its web page here:\n";
/// Another file is put into the place after phux is built, and may be larger: the client with Apple's
/// signature, or the page of a later commit.
const ROOM: usize = 256 * 1024;

/// The Blood terminal client to carry (`commands/attach/blood/client.rs`).
fn bundle_blood_client() {
    println!("cargo::rustc-check-cfg=cfg(blood_client)");
    if carry("PHUX_BLOOD_CLIENT", "", CLIENT, "carried") {
        println!("cargo::rustc-cfg=blood_client");
    }
}

/// The page that `phux web` gives out (`commands/verbs/web.rs`), in the directory that
/// `web-app build` (tools/src/blood) wrote.
fn bundle_web_page() {
    println!("cargo::rustc-check-cfg=cfg(web_page)");
    if carry("PHUX_WEB_PAGE", "phux.page", PAGE, "web_page") {
        println!("cargo::rustc-cfg=web_page");
    }
}

/// Lay out the file that VARIABLE names, or FILE in it, as OUT (`commands/carried.rs`): the mark, the
/// file's id, its length and the length of its place, each eight bytes, then the place.
fn carry(variable: &str, file: &str, mark: &[u8; 32], out: &str) -> bool {
    println!("cargo::rerun-if-env-changed={variable}");
    let Some(named) = std::env::var_os(variable).filter(|path| !path.is_empty()) else {
        return false;
    };
    let mut path = PathBuf::from(named);
    if !file.is_empty() {
        path.push(file);
    }
    if !path.is_absolute() || !path.is_file() {
        println!(
            "cargo::error={variable} must be an absolute path, and {} a file",
            path.display()
        );
        return false;
    }
    println!("cargo::rerun-if-changed={}", path.display());
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("cargo::error=reading {}: {error}", path.display());
            return false;
        }
    };
    let mut hasher = std::hash::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let room = bytes.len() + ROOM;
    let mut carried = mark.to_vec();
    for number in [hasher.finish(), bytes.len() as u64, room as u64] {
        carried.extend(number.to_le_bytes());
    }
    carried.extend(&bytes);
    carried.resize(carried.len() + ROOM, 0);
    let Some(out) = std::env::var_os("OUT_DIR").map(|directory| PathBuf::from(directory).join(out))
    else {
        return false;
    };
    if let Err(error) = std::fs::write(&out, carried) {
        println!("cargo::error=writing {}: {error}", out.display());
        return false;
    }
    true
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
