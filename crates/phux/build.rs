//! Forward the next- or blood-channel identity into the binary.
//!
//! Stable builds leave `PHUX_VERSION_LABEL` equal to the crate version.
//! The next workflow sets `PHUX_BUILD_CHANNEL` to `next` or `blood`, and
//! `PHUX_BUILD_SHA` to the git SHA so `--version` and `phux update --check`
//! can tell such an install from the last stable Cargo version.
//!
//! It also generates the bundled distro and plugin file table
//! (`commands/config/bundled.rs`) by walking those directories, so a new
//! integration template ships without a code change.

#[path = "../phux-server/build/identity.rs"]
mod identity;

use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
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
    bundle_blood_client();
    identity::emit();
}

/// What the carried client begins with. tools/src/blood/carried.ts looks for it in the built phux.
const MARK: &[u8; 32] = b"phux carries its Blood UI here:\n";
/// Apple's signature goes into the client only after phux is built, and it needs room.
const ROOM: usize = 256 * 1024;

/// The Blood terminal client to carry (`commands/attach/blood/client.rs`): the mark, the client's id,
/// its length and the length of its place, each eight bytes, then the place.
fn bundle_blood_client() {
    println!("cargo::rustc-check-cfg=cfg(blood_client)");
    println!("cargo::rerun-if-env-changed=PHUX_BLOOD_CLIENT");
    let Some(client) = std::env::var_os("PHUX_BLOOD_CLIENT").filter(|path| !path.is_empty()) else {
        return;
    };
    let client = PathBuf::from(client);
    if !client.is_absolute() || !client.is_file() {
        println!(
            "cargo::error=PHUX_BLOOD_CLIENT must be the absolute path of a file, not {}",
            client.display()
        );
        return;
    }
    println!("cargo::rerun-if-changed={}", client.display());
    let bytes = match std::fs::read(&client) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("cargo::error=reading {}: {error}", client.display());
            return;
        }
    };
    let mut hasher = std::hash::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let room = bytes.len() + ROOM;
    let mut carried = MARK.to_vec();
    for number in [hasher.finish(), bytes.len() as u64, room as u64] {
        carried.extend(number.to_le_bytes());
    }
    carried.extend(&bytes);
    carried.resize(carried.len() + ROOM, 0);
    let Some(out) = std::env::var_os("OUT_DIR").map(|out| PathBuf::from(out).join("carried"))
    else {
        return;
    };
    if let Err(error) = std::fs::write(&out, carried) {
        println!("cargo::error=writing {}: {error}", out.display());
        return;
    }
    println!("cargo::rustc-cfg=blood_client");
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
