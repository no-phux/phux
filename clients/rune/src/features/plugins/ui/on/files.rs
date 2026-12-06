//! Reading a plugin's UI scripts from its folder, safely: regular `.js` and
//! `.json` files under the folder only, never through a symlink, within
//! fixed caps, read with the descriptor that was checked. The engine's own
//! `Sources::from_dir` follows symlinks and has no caps, so it is not used.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest as _, Sha256};

/// Most script files a plugin's folder may hold.
pub(crate) const MAX_FILES: usize = 64;
/// Largest one file may be, in bytes.
pub(crate) const MAX_FILE: u64 = 256 << 10;
/// Largest all of them together may be, in bytes.
pub(crate) const MAX_TOTAL: u64 = 1 << 20;
/// Most directory entries a walk looks at, so a folder that holds a whole
/// `node_modules` fails fast instead of being read.
const MAX_ENTRIES: usize = 4096;
/// Deepest a walk goes below the folder.
const MAX_DEPTH: usize = 8;

/// One script file: its `/`-separated path under the folder and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Script {
    pub(crate) path: String,
    pub(crate) text: String,
}

/// What a walk saw of each file, to tell a save from nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Stamp(Vec<(String, u64, Option<SystemTime>)>);

/// A file the walk found, not read yet.
struct Found {
    path: String,
    at: PathBuf,
    len: u64,
}

/// Whether `name` is a script the engine may load.
fn is_script(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext == "js" || ext == "json")
}

/// Every script file under `root`, sorted by path, and the walk's stamp.
/// Symlinks are skipped whatever they point at, and so is anything hidden
/// (a name starting with `.`).
fn walk(root: &Path) -> Result<(Vec<Found>, Stamp), String> {
    let mut found = Vec::new();
    let mut stamp = Vec::new();
    let mut seen = 0_usize;
    let mut stack = vec![(root.to_path_buf(), 0_usize)];
    while let Some((dir, depth)) = stack.pop() {
        let entries =
            std::fs::read_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(format!(
                    "its folder holds more than {MAX_ENTRIES} entries; keep only its scripts there"
                ));
            }
            let entry = entry.map_err(|error| format!("{}: {error}", dir.display()))?;
            visit(root, &entry, depth, &mut stack, &mut found, &mut stamp)?;
        }
    }
    if found.len() > MAX_FILES {
        return Err(format!(
            "it has {} script files; at most {MAX_FILES} load",
            found.len()
        ));
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    stamp.sort();
    Ok((found, Stamp(stamp)))
}

/// Classify one directory entry without following a symlink. The caller counts
/// every entry, including those skipped here, before visiting it.
fn visit(
    root: &Path,
    entry: &std::fs::DirEntry,
    depth: usize,
    stack: &mut Vec<(PathBuf, usize)>,
    found: &mut Vec<Found>,
    stamp: &mut Vec<(String, u64, Option<SystemTime>)>,
) -> Result<(), String> {
    let name = entry.file_name().to_string_lossy().into_owned();
    if name.starts_with('.') {
        return Ok(());
    }
    // The entry's own type: a symlink reads as one, never as its target.
    let Ok(kind) = entry.file_type() else {
        return Ok(());
    };
    let at = entry.path();
    if kind.is_dir() {
        if depth < MAX_DEPTH {
            stack.push((at, depth + 1));
        }
        return Ok(());
    }
    if !kind.is_file() || !is_script(&name) {
        return Ok(());
    }
    let meta = entry
        .metadata()
        .map_err(|error| format!("{}: {error}", at.display()))?;
    let path = relative(root, &at)?;
    stamp.push((path.clone(), meta.len(), meta.modified().ok()));
    found.push(Found {
        path,
        at,
        len: meta.len(),
    });
    Ok(())
}

fn relative(root: &Path, at: &Path) -> Result<String, String> {
    let rel = at
        .strip_prefix(root)
        .map_err(|_| format!("{} is outside the plugin folder", at.display()))?;
    let parts: Option<Vec<&str>> = rel
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect();
    parts
        .map(|parts| parts.join("/"))
        .ok_or_else(|| format!("{} is not a UTF-8 path", at.display()))
}

/// The walk's stamp alone: what a poll compares to see a save.
pub(crate) fn stamp(root: &Path) -> Result<Stamp, String> {
    walk(root).map(|(_, stamp)| stamp)
}

/// Open `at` for reading without following a symlink put there since the
/// walk, and check it is still a regular file.
fn open(at: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(at)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok(file)
}

/// Every script under `root`, within the caps, and the walk's stamp.
pub(crate) fn read(root: &Path) -> Result<(Vec<Script>, Stamp), String> {
    let (found, stamp) = walk(root)?;
    let mut total = 0_u64;
    let mut scripts = Vec::with_capacity(found.len());
    for file in found {
        if file.len > MAX_FILE {
            return Err(format!(
                "{} is {} bytes; one file may be at most {MAX_FILE}",
                file.path, file.len
            ));
        }
        let mut text = String::new();
        let read = open(&file.at).and_then(|handle| {
            // Never more than the cap, whatever the file grew to since.
            handle.take(MAX_FILE + 1).read_to_string(&mut text)
        });
        read.map_err(|error| format!("{}: {error}", file.path))?;
        let len = text.len() as u64;
        if len > MAX_FILE {
            return Err(format!(
                "{} grew past {MAX_FILE} bytes as it was read",
                file.path
            ));
        }
        total += len;
        if total > MAX_TOTAL {
            return Err(format!("its scripts are over {MAX_TOTAL} bytes together"));
        }
        scripts.push(Script {
            path: file.path,
            text,
        });
    }
    Ok((scripts, stamp))
}

/// The SHA-256 of what a person allows: the plugin's id, its `[ui]` table
/// and every script, each length-prefixed so no two inputs hash alike.
pub(crate) fn hash(
    id: &str,
    ui: &phux_config::plugin::PluginManifestUi,
    scripts: &[Script],
) -> String {
    let mut digest = Sha256::new();
    let mut put = |part: &[u8]| {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part);
    };
    put(id.as_bytes());
    put(ui.entry.as_bytes());
    put(ui.contract.as_bytes());
    for capability in &ui.capabilities {
        put(capability.as_bytes());
    }
    put(b"files");
    for script in scripts {
        put(script.path.as_bytes());
        put(script.text.as_bytes());
    }
    let bytes = digest.finalize();
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
