//! The manifests as TOML: those built in, and those of the config directory.

use tracing::warn;

use super::BUILTIN_MANIFESTS;

/// Directory of `*.toml` manifests overriding or extending the built-ins.
const ENV_RULES_DIR: &str = "PHUX_AGENT_RULES_DIR";

/// Largest override manifest that will be read, in bytes.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// Most `*.toml` files the override directory contributes (in sorted order).
const MAX_OVERRIDE_MANIFESTS: usize = 64;

/// Every manifest in load order, as `(source, text)`: the built-ins, then
/// the override directory's `*.toml` (sorted, capped, size-checked).
pub(crate) fn manifest_texts() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = BUILTIN_MANIFESTS
        .iter()
        .map(|(kind, text)| (format!("builtin:{kind}"), (*text).to_owned()))
        .collect();
    let Some(dir) = overrides_dir() else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    // Sorted, so overrides and the cap resolve the same way on every boot.
    let mut paths: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    if paths.len() > MAX_OVERRIDE_MANIFESTS {
        warn!(
            dir = %dir.display(),
            found = paths.len(),
            limit = MAX_OVERRIDE_MANIFESTS,
            "agent-detect: too many override manifests; loading the first {MAX_OVERRIDE_MANIFESTS} \
             in sorted order and ignoring the rest",
        );
        paths.truncate(MAX_OVERRIDE_MANIFESTS);
    }
    for path in paths {
        // Size-check before reading, so a huge file is never pulled in.
        match std::fs::metadata(&path) {
            Ok(meta) if meta.len() > MAX_MANIFEST_BYTES => {
                warn!(
                    path = %path.display(),
                    bytes = meta.len(),
                    limit = MAX_MANIFEST_BYTES,
                    "agent-detect: manifest is too large; dropped unread",
                );
                continue;
            }
            Ok(_) => {}
            Err(err) => {
                warn!(path = %path.display(), error = %err, "agent-detect: unreadable manifest");
                continue;
            }
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => out.push((path.to_string_lossy().into_owned(), text)),
            Err(err) => {
                warn!(path = %path.display(), error = %err, "agent-detect: unreadable manifest");
            }
        }
    }
    out
}

/// `$PHUX_AGENT_RULES_DIR`, else `$XDG_CONFIG_HOME/phux/agent-rules`, else
/// `$HOME/.config/phux/agent-rules`.
fn overrides_dir() -> Option<std::path::PathBuf> {
    if let Ok(dir) = std::env::var(ENV_RULES_DIR) {
        return (!dir.is_empty()).then(|| std::path::PathBuf::from(dir));
    }
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|s| !s.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("phux").join("agent-rules"))
}
