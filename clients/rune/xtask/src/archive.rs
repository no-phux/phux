//! Use Ubuntu's canonical HTTPS archive on ephemeral Linux CI runners.
//!
//! ```text
//! sudo xtask configure-ubuntu-archive [APT_DIR]   (default /etc/apt)
//! ```
//!
//! Keep the runner's suites, components, architectures and signing keys
//! intact. Only regional EC2 archive URLs change; ARM ports and other
//! sources do not.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use regex::Regex;

const CANONICAL: &str = "https://archive.ubuntu.com/ubuntu";

/// A regional EC2 archive URL standing alone (whitespace or line edge on
/// both sides), with the character after it, if any, kept in group 2.
const REGIONAL: &str =
    r"(^|\s)https?://[a-z]{2}(?:-[a-z]+)+-[0-9]+\.ec2\.archive\.ubuntu\.com/ubuntu([/\s]|$)";

pub(crate) fn canonical_archive(text: &str) -> String {
    let Ok(regional) = Regex::new(REGIONAL) else {
        return text.to_owned();
    };
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('#') {
            out.push_str(line);
            continue;
        }
        // A match keeps the space after it, which the next URL may need:
        // replace until nothing more matches.
        let mut line = line.to_owned();
        while regional.is_match(&line) {
            line = regional
                .replace_all(&line, format!("${{1}}{CANONICAL}${{2}}").as_str())
                .into_owned();
        }
        out.push_str(&line);
    }
    out
}

fn sorted(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().ends_with(suffix))
        .collect();
    found.sort();
    found
}

pub(crate) fn configure_sources(root: &Path) -> Result<Vec<PathBuf>> {
    let includes = root.join("sources.list.d");
    let mut sources = vec![root.join("apt-mirrors.txt"), root.join("sources.list")];
    sources.extend(sorted(&includes, ".list"));
    sources.extend(sorted(&includes, ".sources"));
    let mut changed = Vec::new();
    for source in sources.into_iter().filter(|s| s.is_file()) {
        let original =
            std::fs::read_to_string(&source).with_context(|| source.display().to_string())?;
        let updated = canonical_archive(&original);
        if updated != original {
            std::fs::write(&source, updated).with_context(|| source.display().to_string())?;
            println!(
                "Using canonical Ubuntu HTTPS archive in {}",
                source.display()
            );
            changed.push(source);
        }
    }
    Ok(changed)
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let root = match args {
        [] => PathBuf::from("/etc/apt"),
        [root] => PathBuf::from(root),
        _ => bail!(crate::cli::Usage(
            "usage: cargo xtask configure-ubuntu-archive [APT_DIR]"
        )),
    };
    configure_sources(&root)?;
    Ok(0)
}

#[cfg(test)]
mod tests;
