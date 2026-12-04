//! The terminal's `list_dir`, read from this machine's filesystem: phux
//! serves Terminals from the machine the script runs on.

use std::fs::DirEntry;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::host::{ApiError, Args};

use super::args;

/// Entries returned when `limit` is unset.
const DEFAULT_LIMIT: usize = 2000;

/// `list_dir`: the subdirectories of `path` (and its files with `files`),
/// `~` and relative paths resolved against `cwd`, the terminal's directory.
pub(super) fn list_dir(cwd: Option<&str>, args: &Args) -> Result<Value, ApiError> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = resolve(
        args::text(args, "path")?.unwrap_or(""),
        cwd,
        home.as_deref(),
    )?;
    let query = Query {
        prefix: args::optional(args, "prefix")?.map(str::to_lowercase),
        limit: args::integer(args, "limit")?
            .and_then(|limit| usize::try_from(limit).ok())
            .filter(|limit| *limit > 0)
            .unwrap_or(DEFAULT_LIMIT),
        files: args::flag(args, "files")?,
    };
    let (status, entries, truncated) = match std::fs::read_dir(&path) {
        Ok(read) => {
            let (entries, truncated) = query.collect(read.flatten());
            ("ok", entries, truncated)
        }
        Err(error) => (status(&path, error.kind()), Vec::new(), false),
    };
    Ok(json!({
        "path": path.display().to_string(),
        "home": home.map(|home| home.display().to_string()).unwrap_or_default(),
        "status": status,
        "entries": entries,
        "truncated": truncated,
    }))
}

/// The absolute directory `path` names.
fn resolve(path: &str, cwd: Option<&str>, home: Option<&Path>) -> Result<PathBuf, ApiError> {
    let unknown = |what: &str| ApiError::bad_request(format!("the {what} is unknown"));
    if path == "~" || path.starts_with("~/") {
        let home = home.ok_or_else(|| unknown("home directory"))?;
        return Ok(home.join(path.trim_start_matches('~').trim_start_matches('/')));
    }
    let path = Path::new(path);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = cwd.ok_or_else(|| unknown("terminal's working directory"))?;
    Ok(Path::new(cwd).join(path))
}

/// Rex's word for why a directory couldn't be read.
fn status(path: &Path, kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "missing",
        ErrorKind::PermissionDenied => "denied",
        _ if path.exists() => "not_dir",
        _ => "missing",
    }
}

/// Which entries to list.
struct Query {
    prefix: Option<String>,
    limit: usize,
    files: bool,
}

impl Query {
    /// The matching entries, and whether `limit` cut any.
    fn collect(&self, entries: impl Iterator<Item = DirEntry>) -> (Vec<Value>, bool) {
        let mut out = Vec::new();
        for entry in entries.filter_map(|entry| self.entry(&entry)) {
            if out.len() == self.limit {
                return (out, true);
            }
            out.push(entry);
        }
        (out, false)
    }

    fn entry(&self, entry: &DirEntry) -> Option<Value> {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(prefix) = &self.prefix
            && !name.to_lowercase().starts_with(prefix)
        {
            return None;
        }
        let symlink = entry.file_type().ok()?.is_symlink();
        // `metadata` follows a link; a link that leads nowhere is left out.
        let is_dir = std::fs::metadata(entry.path()).ok()?.is_dir();
        if !is_dir && !self.files {
            return None;
        }
        let mut out = Map::new();
        out.insert("name".into(), name.into());
        if symlink {
            out.insert("symlink".into(), true.into());
        }
        if self.files && !is_dir {
            out.insert("file".into(), true.into());
        }
        Some(Value::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(value: Value) -> Args {
        match value {
            Value::Object(map) => map,
            _ => Args::new(),
        }
    }

    fn names(listed: &Value) -> Vec<String> {
        let mut names: Vec<String> = listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn lists_directories_relative_to_the_terminal_and_files_on_request() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub/Alpha")).unwrap();
        std::fs::create_dir(dir.path().join("sub/beta")).unwrap();
        std::fs::write(dir.path().join("sub/file.txt"), "x").unwrap();
        let cwd = dir.path().to_str().unwrap();

        let listed = list_dir(Some(cwd), &args(json!({"path": "sub"}))).unwrap();
        assert_eq!(listed["status"], "ok");
        assert_eq!(listed["path"], dir.path().join("sub").display().to_string());
        assert_eq!(names(&listed), ["Alpha", "beta"]);
        assert_eq!(listed["truncated"], false);

        let files = list_dir(Some(cwd), &args(json!({"path": "sub", "files": true}))).unwrap();
        assert_eq!(names(&files), ["Alpha", "beta", "file.txt"]);

        let prefixed = list_dir(Some(cwd), &args(json!({"path": "sub", "prefix": "a"}))).unwrap();
        assert_eq!(names(&prefixed), ["Alpha"]);

        let limited = list_dir(Some(cwd), &args(json!({"path": "sub", "limit": 1}))).unwrap();
        assert_eq!(limited["entries"].as_array().unwrap().len(), 1);
        assert_eq!(limited["truncated"], true);

        let here = list_dir(Some(cwd), &Args::new()).unwrap();
        assert_eq!(names(&here), ["sub"]);
    }

    #[test]
    fn unreadable_paths_report_a_status() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("file"), "x").unwrap();
        let cwd = dir.path().to_str().unwrap();
        let status = |path: &str| {
            list_dir(Some(cwd), &args(json!({"path": path}))).unwrap()["status"].clone()
        };
        assert_eq!(status("nope"), "missing");
        assert_eq!(status("file"), "not_dir");
        assert_eq!(
            list_dir(None, &args(json!({"path": "rel"})))
                .unwrap_err()
                .code,
            "bad_request"
        );
    }

    #[test]
    fn tilde_is_the_home_directory() {
        let home = Path::new("/home/me");
        assert_eq!(resolve("~", None, Some(home)).unwrap(), home);
        assert_eq!(
            resolve("~/src", None, Some(home)).unwrap(),
            home.join("src")
        );
        assert_eq!(resolve("/etc", None, None).unwrap(), Path::new("/etc"));
    }
}
