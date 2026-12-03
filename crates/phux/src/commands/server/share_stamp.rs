//! Stamp of the config files a share reload watches.
//!
//! The content hash uses the bytes [`loaded_config_sources`](phux_config::loaded_config_sources)
//! already read. It is mixed into the stamp when there is no previous
//! observation, and later only when mtime, length, and (on Unix) inode and
//! ctime still match that observation. A different identity moves the stamp
//! on its own.
//!
//! A file that is not a regular file, or is larger than
//! [`SHARE_CONFIG_STAMP_MAX_BYTES`](phux_config::SHARE_CONFIG_STAMP_MAX_BYTES),
//! is unreadable. The server turns that error into an unreadable share view.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One watched file's last identity, content hash, and the stamp we returned.
#[derive(Clone, Copy)]
struct Observed {
    id: Identity,
    hash: u128,
    stamp: u128,
}

/// Cheap identity. Content is consulted only when this matches.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    mtime: u128,
    len: u64,
    ino: u64,
    ctime: u128,
}

static SEEN: Mutex<Vec<(PathBuf, Observed)>> = Mutex::new(Vec::new());

/// Root text plus the stamp of every file that load read.
pub(super) struct Stamped {
    pub(super) stamp: u128,
    pub(super) text: String,
}

/// Read `path` once and stamp it. A non-regular or oversized file is an error.
///
/// # Errors
///
/// The loader's error when a watched file cannot be read, including a FIFO,
/// a device, or a file over the stamp cap. A missing root is an empty stamp.
pub(super) fn stamp(path: &Path) -> Result<Stamped, String> {
    let sources =
        phux_config::loaded_config_sources(path, Some(phux_config::SHARE_CONFIG_STAMP_MAX_BYTES))
            .map_err(|err| err.to_string())?;
    let mut folded = 0u128;
    for source in &sources {
        let part = match &source.text {
            Some(text) => file_stamp(&source.path, text)?,
            None => 0,
        };
        folded = folded.wrapping_mul(0x1000_0000_01b3) ^ part;
    }
    // The resolver ends with the root, which is the text to parse.
    let text = sources
        .last()
        .and_then(|source| source.text.clone())
        .unwrap_or_default();
    Ok(Stamped {
        stamp: folded,
        text,
    })
}

fn file_stamp(path: &Path, text: &str) -> Result<u128, String> {
    let meta = std::fs::metadata(path).map_err(|err| err.to_string())?;
    Ok(remember(path, identity(&meta), text))
}

fn remember(path: &Path, id: Identity, text: &str) -> u128 {
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, prev)) = seen.iter_mut().find(|(seen_path, _)| seen_path == path) {
        return revisit(prev, id, text);
    }
    let hash = content_hash(text);
    let stamp = mix_identity(id) ^ hash;
    seen.push((path.to_path_buf(), Observed { id, hash, stamp }));
    stamp
}

/// Hash only when this identity matches the one we stored. The first
/// observation has nothing to match, so its stamp includes the hash and
/// later unchanged reads stay put.
fn revisit(prev: &mut Observed, id: Identity, text: &str) -> u128 {
    if prev.id != id {
        let stamp = mix_identity(id);
        // The bytes are already loaded. Keep their hash so the next
        // unchanged read returns this stamp; the stamp itself does not
        // mix the hash in, because the identity move is the change.
        *prev = Observed {
            id,
            hash: content_hash(text),
            stamp,
        };
        return stamp;
    }
    let hash = content_hash(text);
    if prev.hash == hash {
        return prev.stamp;
    }
    let stamp = mix_identity(id) ^ hash;
    *prev = Observed { id, hash, stamp };
    stamp
}

fn mix_identity(id: Identity) -> u128 {
    let mut stamp = id.mtime;
    stamp = stamp.wrapping_mul(0x1000_0000_01b3) ^ u128::from(id.len);
    stamp = stamp.wrapping_mul(0x1000_0000_01b3) ^ u128::from(id.ino);
    stamp.wrapping_mul(0x1000_0000_01b3) ^ id.ctime
}

fn content_hash(text: &str) -> u128 {
    let mut content = 0u128;
    for (index, byte) in text.bytes().enumerate() {
        content = content
            .wrapping_mul(0x0000_0100_0000_01b3)
            .wrapping_add(u128::from(byte))
            .wrapping_add(index as u128);
    }
    content
}

fn identity(meta: &std::fs::Metadata) -> Identity {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos());
    #[cfg(unix)]
    let (ino, ctime) = unix_identity(meta);
    #[cfg(not(unix))]
    let (ino, ctime) = (0, 0);
    Identity {
        mtime,
        len: meta.len(),
        ino,
        ctime,
    }
}

#[cfg(unix)]
fn unix_identity(meta: &std::fs::Metadata) -> (u64, u128) {
    use std::os::unix::fs::MetadataExt;
    let secs = u64::try_from(meta.ctime()).unwrap_or(0);
    let nsec = u64::try_from(meta.ctime_nsec()).unwrap_or(0);
    let ctime = u128::from(secs)
        .saturating_mul(1_000_000_000)
        .saturating_add(u128::from(nsec));
    (meta.ino(), ctime)
}

/// Pretend the stored identity is the file's identity now, and that the
/// stamp is the identity alone. A later read reloads only when the bytes hash
/// differently.
#[cfg(test)]
pub(super) fn pin_identity_to_current_metadata(path: &Path) {
    let meta = std::fs::metadata(path).expect("metadata");
    let id = identity(&meta);
    let stamp = mix_identity(id);
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(index) = seen.iter().position(|(seen_path, _)| seen_path == path) else {
        panic!("no observation for {}", path.display());
    };
    seen[index].1.id = id;
    seen[index].1.stamp = stamp;
}

#[cfg(test)]
thread_local! {
    static BEFORE_PARSE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

/// Run `hook` after the stamp read and before the cache-miss parse.
#[cfg(test)]
pub(super) fn before_share_parse(hook: impl FnOnce() + 'static) {
    BEFORE_PARSE.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Take and run the hook installed by [`before_share_parse`], if any.
#[cfg(test)]
pub(super) fn run_before_parse() {
    let hook = BEFORE_PARSE.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook();
    }
}

/// The stamp stored for `path` after [`pin_identity_to_current_metadata`].
#[cfg(test)]
pub(super) fn observed_stamp(path: &Path) -> u128 {
    SEEN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(seen_path, _)| seen_path == path)
        .map(|(_, prev)| prev.stamp)
        .expect("observation")
}
