//! The release rules of a Rune tag, in one tested place.
//!
//! ```text
//! cargo xtask feed build VERSION SHA DIST_DIR PROTOCOL_SOURCE > rune.json
//! cargo xtask feed newest < tags
//! cargo xtask feed preflight TAG CARGO_TOML RELEASE_NOTES
//! cargo xtask feed release-flags VERSION
//! ```
//!
//! `build` writes the update feed: digests from the sidecars the release
//! signs, sizes from the archives. The app believes a digest only once it
//! matches the minisigned sidecar. `newest` prints the highest tag on stdin in
//! the order clients use (src/updates.rs): 0.1.0 sorts after its alphas, and a
//! rune-v tag that order can't place is a failure. `preflight` refuses a tag
//! before anything builds; `release-flags` prints `gh release create` flags.

use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::json;

/// Each target clients update and the tail of its archive's name.
pub(crate) const ARCHIVES: &[(&str, &str)] = &[
    ("aarch64-apple-darwin", "macos-arm64.zip"),
    ("x86_64-unknown-linux-gnu", "linux-x86_64.tar.gz"),
    ("aarch64-unknown-linux-gnu", "linux-aarch64.tar.gz"),
];
pub(crate) const TAG_PREFIX: &str = "rune-v";

/// `(major, minor, patch, alpha)` of a version clients accept.
pub(crate) fn parse_version(version: &str) -> Option<(u64, u64, u64, Option<u64>)> {
    let n = "(0|[1-9][0-9]*)";
    let pattern = Regex::new(&format!(r"^{n}\.{n}\.{n}(?:-alpha\.{n})?$")).ok()?;
    let found = pattern.captures(version)?;
    let number = |i| {
        found
            .get(i)
            .map(|m: regex::Match<'_>| m.as_str().parse().ok())
    };
    Some((number(1)??, number(2)??, number(3)??, number(4).flatten()))
}

/// A sortable key for a version clients accept: a release after its alphas.
fn version_key(version: &str) -> Option<(u64, u64, u64, u8, u64)> {
    let (major, minor, patch, alpha) = parse_version(version)?;
    Some(alpha.map_or((major, minor, patch, 1, 0), |a| (major, minor, patch, 0, a)))
}

fn key(tag: &str) -> Option<(u64, u64, u64, u8, u64)> {
    version_key(tag.strip_prefix(TAG_PREFIX)?)
}

/// The highest rune-v tag; other products' tags are not ours to judge.
pub(crate) fn newest<'a>(tags: &[&'a str]) -> Result<&'a str> {
    let ours: Vec<&str> = tags
        .iter()
        .copied()
        .filter(|t| t.starts_with(TAG_PREFIX))
        .collect();
    let suspect: Vec<&str> = ours.iter().copied().filter(|t| key(t).is_none()).collect();
    if !suspect.is_empty() {
        bail!("clients can't order {}", suspect.join(", "));
    }
    ours.into_iter()
        .max_by_key(|t| key(t))
        .context("no rune-v tag")
}

pub(crate) fn cargo_version(manifest: &str) -> Option<&str> {
    manifest
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
}

/// Every reason `tag` must not build; empty when it may.
pub(crate) fn preflight(tag: &str, manifest: &str, notes: &str) -> Vec<String> {
    let Some(version) = tag.strip_prefix(TAG_PREFIX) else {
        return vec![format!("{tag} is not a rune-v tag")];
    };
    let mut problems = Vec::new();
    if version_key(version).is_none() {
        problems.push(format!(
            "clients refuse {version}: use X.Y.Z or X.Y.Z-alpha.N"
        ));
    }
    let declared = cargo_version(manifest);
    if declared != Some(version) {
        problems.push(format!(
            "Cargo.toml is {}, the tag is {version}",
            declared.unwrap_or("None")
        ));
    }
    let header = format!("**Phux Rune {version}**");
    if !notes.starts_with(&header) {
        problems.push(format!("RELEASE_NOTES.md must open with {header}"));
    }
    problems
}

pub(crate) fn release_flags(version: &str) -> Result<Vec<String>> {
    if version_key(version).is_none() {
        bail!("clients refuse {version}");
    }
    let mut flags = vec!["--title".to_owned(), format!("Phux Rune {version}")];
    if version.contains('-') {
        flags[1] += " (alpha)";
        flags.push("--prerelease".to_owned());
    }
    Ok(flags)
}

fn entry(dist: &Path, archive: &str) -> Result<serde_json::Value> {
    let path = dist.join(archive);
    let sidecar = std::fs::read_to_string(dist.join(format!("{archive}.sha256")))
        .with_context(|| format!("{archive}.sha256"))?;
    let [digest, name] = sidecar.split_whitespace().collect::<Vec<_>>()[..] else {
        bail!("{archive}.sha256 is not `DIGEST  NAME`");
    };
    if name.trim_start_matches('*') != archive {
        bail!("{archive}.sha256 names {name}");
    }
    let size = std::fs::metadata(&path)
        .with_context(|| path.display().to_string())?
        .len();
    Ok(json!({ "sha256": digest, "size": size }))
}

fn build(version: &str, sha: &str, dist: &Path, source: &Path) -> Result<serde_json::Value> {
    let lib = std::fs::read_to_string(source).with_context(|| source.display().to_string())?;
    let pattern =
        Regex::new(r"PROTOCOL_VERSION: Version = Version \{\s*major: (\d+),\s*minor: (\d+)")?;
    let found = pattern
        .captures(&lib)
        .with_context(|| format!("no PROTOCOL_VERSION in {}", source.display()))?;
    let mut targets = serde_json::Map::new();
    for (target, suffix) in ARCHIVES {
        targets.insert(
            (*target).to_owned(),
            entry(dist, &format!("phux-rune-{version}-{suffix}"))?,
        );
    }
    Ok(json!({
        "schema": 1,
        "version": version,
        "sha": sha,
        "protocol": format!("{}.{}", &found[1], &found[2]),
        "targets": targets,
    }))
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    run(
        args,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
    )
}

pub(crate) fn run(args: &[String], stdin: &mut dyn Read, out: &mut dyn Write) -> Result<u8> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["build", version, sha, dist, source] => {
            let feed = build(version, sha, Path::new(dist), Path::new(source))?;
            writeln!(out, "{}", serde_json::to_string_pretty(&feed)?)?;
        }
        ["newest"] => {
            let mut text = String::new();
            stdin.read_to_string(&mut text)?;
            writeln!(
                out,
                "{}",
                newest(&text.split_whitespace().collect::<Vec<_>>())?
            )?;
        }
        ["preflight", tag, manifest, notes] => {
            let problems = preflight(
                tag,
                &std::fs::read_to_string(manifest)?,
                &std::fs::read_to_string(notes)?,
            );
            if !problems.is_empty() {
                bail!("{}", problems.join("\n"));
            }
        }
        ["release-flags", version] => writeln!(out, "{}", release_flags(version)?.join("\n"))?,
        _ => bail!("usage: cargo xtask feed build|newest|preflight|release-flags ..."),
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
