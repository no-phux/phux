use crate::wire::{EffectValue, MAX_PATH_BYTES, MAX_PATH_TOTAL_BYTES, MAX_PATHS, MAX_SCREEN_BYTES};

impl EffectValue {
    /// Validate semantic read-result bounds before building a reply. Adapters must
    /// truncate on UTF-8 boundaries and set `truncated` when results are omitted.
    /// No filesystem search or observation is performed here.
    /// # Errors
    /// Excessive screen/path data or malformed/duplicate paths.
    pub fn validate_bounds(&self) -> Result<(), String> {
        match self {
            Self::Paths { paths, .. } => validate_paths(paths),
            Self::Screen { text, .. } if text.len() > MAX_SCREEN_BYTES => {
                Err("screen text exceeds byte limit".into())
            }
            _ => Ok(()),
        }
    }
}

fn validate_paths(paths: &[String]) -> Result<(), String> {
    if paths.len() > MAX_PATHS {
        return Err("too many paths".into());
    }
    let mut total = 0;
    let mut seen = std::collections::BTreeSet::new();
    for path in paths {
        validate_path(path)?;
        if !seen.insert(path) {
            return Err("duplicate path".into());
        }
        total += path.len();
    }
    if total > MAX_PATH_TOTAL_BYTES {
        return Err("paths exceed total byte limit".into());
    }
    Ok(())
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.contains('\0') {
        return Err("path is empty, excessive or contains NUL".into());
    }
    Ok(())
}
