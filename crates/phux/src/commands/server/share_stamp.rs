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
