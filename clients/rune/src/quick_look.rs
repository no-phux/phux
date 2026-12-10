//! Which file a path in terminal output names, for Quick Look (⌘Y) and
//! ⌘-click.

use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
pub(crate) mod panel;

/// The existing file `token` names, relative to `cwd`. Quotes and brackets
/// around it go, and so do a trailing `:line:col` and sentence punctuation,
/// as compilers and prose print paths.
pub(crate) fn resolve(token: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let wrap = |c| matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>');
    let mut token = token.trim();
    loop {
        token = token.trim_matches(wrap);
        if token.is_empty() {
            return None;
        }
        if let Some(path) = absolute(token, cwd).filter(|p| p.exists()) {
            return Some(path);
        }
        token = match token.strip_suffix(['.', ',', ';', ':']) {
            Some(shorter) => shorter,
            None => token.rsplit_once(':')?.0,
        };
    }
}

fn absolute(token: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if token == "~" {
        return home();
    }
    if let Some(rest) = token.strip_prefix("~/") {
        return Some(home()?.join(rest));
    }
    let path = Path::new(token);
    if path.is_absolute() {
        Some(path.to_owned())
    } else {
        Some(cwd?.join(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_against_the_cwd_and_shed_what_output_adds() {
        let dir = std::env::temp_dir().join(format!("phux-quick-look-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("README.md"), "hi").unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        let cwd = Some(dir.as_path());
        assert_eq!(resolve("README.md", cwd), Some(dir.join("README.md")));
        assert_eq!(resolve("'README.md'.", cwd), Some(dir.join("README.md")));
        assert_eq!(
            resolve("src/main.rs:12:3:", cwd),
            Some(dir.join("src/main.rs"))
        );
        assert_eq!(resolve("(src/main.rs)", cwd), Some(dir.join("src/main.rs")));
        let absolute = dir.join("README.md").display().to_string();
        assert_eq!(resolve(&absolute, None), Some(dir.join("README.md")));
        assert_eq!(resolve("README.md", None), None);
        assert_eq!(resolve("missing.md", cwd), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
