//! Checkout path boundary.
//!
//! [`relative`] stays strict. Log, diff, read, and stage collapse `//`, an
//! interior `/./`, and one trailing `/` before the check.

use std::io;

use super::{CheckoutError, MAX_PATHS, Result};

/// A checkout-relative path: non-empty, plain components only, nothing that
/// names `.git`.
///
/// `a//b`, `a/./b`, and a trailing slash are refused rather than rewritten.
/// Log, diff, read, and stage collapse those three forms before this check;
/// this function does not.
pub fn relative(path: &str) -> Result<&str> {
    checked(path).map(|_| path)
}

pub(super) fn checked(path: &str) -> Result<phux_protocol::share::path::RelPath> {
    phux_protocol::share::path::relative(path)
        .map_err(|error| CheckoutError::InvalidPath(format!("{path:?} {}", error.reason())))
}

/// The path Log, Diff, Read, and Stage hand to [`checked`].
///
/// `//`, an interior `/./`, and one trailing `/` are collapsed. `..`, a
/// leading `/` or `./`, NUL, and `.git` are not, so [`checked`] still
/// refuses them. [`phux_protocol::share::path::relative`] stays strict.
pub(super) fn checkout_rel(path: &str) -> Result<phux_protocol::share::path::RelPath> {
    let collapsed = collapse_checkout_separators(path);
    checked(&collapsed)
}

fn collapse_checkout_separators(path: &str) -> String {
    if !path.contains("//") && !path.contains("/./") && !path.ends_with('/') {
        return path.to_owned();
    }
    let mut text = path.to_owned();
    loop {
        let collapsed = text.replace("//", "/").replace("/./", "/");
        if collapsed == text {
            break;
        }
        text = collapsed;
    }
    if text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text
}

pub(super) fn path_list(paths: &[String]) -> Result<Vec<String>> {
    if paths.is_empty() || paths.len() > MAX_PATHS {
        return Err(CheckoutError::InvalidRequest(format!(
            "name between 1 and {MAX_PATHS} paths"
        )));
    }
    paths
        .iter()
        .map(|path| checkout_rel(path).map(|rel| rel.as_str().to_owned()))
        .collect()
}

pub(super) fn map_open(path: &str, error: &phux_beneath::Error) -> CheckoutError {
    match error.kind() {
        phux_beneath::ErrorKind::NotFound => {
            CheckoutError::NotFound(format!("{path} does not exist"))
        }
        phux_beneath::ErrorKind::Symlink => {
            CheckoutError::InvalidPath(format!("{path} crosses a symbolic link"))
        }
        phux_beneath::ErrorKind::Io => error.io_source().map_or_else(
            || CheckoutError::Io(format!("Could not open {path}")),
            |source| io_error(&format!("Could not open {path}"), source),
        ),
        _ => CheckoutError::InvalidPath(format!("{path:?} {}", error.reason())),
    }
}

pub(super) fn io_error(what: &str, error: &io::Error) -> CheckoutError {
    if error.kind() == io::ErrorKind::NotFound {
        CheckoutError::NotFound(format!("{what}: {error}"))
    } else {
        CheckoutError::Io(format!("{what}: {error}"))
    }
}
