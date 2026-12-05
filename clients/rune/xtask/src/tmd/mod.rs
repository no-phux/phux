//! Bundle an immutable, digest-verified tmd release; never run its
//! installer.
//!
//! ```text
//! cargo xtask bundle-tmd BINARIES_DIR NOTICES_DIR
//! ```
//!
//! On Apple silicon it builds the pinned source for macOS 14 (upstream's
//! binary needs 15); elsewhere it unpacks the pinned release archive.

#[cfg(test)]
mod tests;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::process::{Cmd, Runner, System};

pub(crate) const VERSION: &str = "0.2.0";
pub(crate) const SOURCE_REV: &str = "3df118740ae4ad25fc928df0ae3832831c985164";
pub(crate) const SOURCE_SHA256: &str =
    "ce781dee84191be150fe1acc8bf7d865fef5ba52354271d5b82b6f7b0592471a";
pub(crate) const MACOS_TARGET: &str = "aarch64-macos.14.0.0";
// Keep these identical to dev/zig-mirrors/build.zig.zon (pin-agreement test).
pub(crate) const ARO_URL: &str =
    "https://deps.files.ghostty.org/aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b.tar.gz";
pub(crate) const ARO_HASH: &str = "aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa";
pub(crate) const MAX_ARCHIVE_SIZE: u64 = 64 * 1024 * 1024;
/// Two names.
type Pair = (&'static str, &'static str);
/// `(system, machine)` → `(release target, archive SHA-256)`.
pub(crate) const DIGESTS: &[(Pair, Pair)] = &[
    (
        ("Linux", "aarch64"),
        (
            "aarch64-linux",
            "cd52ae76510b09d1d60af00c42dcf2c70040c0bb0fb7d2e00f8602627013408b",
        ),
    ),
    (
        ("Linux", "x86_64"),
        (
            "x86_64-linux",
            "9e807bc5a68274d2d69246aab14fd5d5746809e6ffc0c319a2e0d592e9b0a22b",
        ),
    ),
];
const MEMBER_LIMIT: u64 = 8 * 1024 * 1024;

/// The pins a build trusts; tests substitute their own.
#[derive(Debug, Clone)]
pub(crate) struct Pins {
    pub(crate) source_sha256: String,
    pub(crate) aro_url: String,
    pub(crate) aro_hash: String,
    pub(crate) max_archive_size: u64,
}

impl Default for Pins {
    fn default() -> Self {
        Self {
            source_sha256: SOURCE_SHA256.to_owned(),
            aro_url: ARO_URL.to_owned(),
            aro_hash: ARO_HASH.to_owned(),
            max_archive_size: MAX_ARCHIVE_SIZE,
        }
    }
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(data)
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

fn run_cmd(run: &mut dyn Runner, cmd: &Cmd) -> Result<crate::process::Output> {
    run.run(cmd).with_context(|| cmd.argv.join(" "))
}

/// The three files a bundle carries.
pub(crate) struct Payload {
    pub(crate) tmd: Vec<u8>,
    pub(crate) license: Vec<u8>,
    pub(crate) notices: Vec<u8>,
}

pub(crate) fn unpack(data: &[u8], digest: &str, binaries: &Path, notices: &Path) -> Result<()> {
    if sha256_hex(data) != digest {
        bail!("tmd archive checksum mismatch");
    }
    // Read only these regular files, never extract archive-supplied paths.
    let mut found: [Option<Vec<u8>>; 3] = [None, None, None];
    let names = ["tmd", "LICENSE", "THIRD_PARTY_NOTICES.md"];
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().into_owned();
        let Some(slot) = names.iter().position(|n| *n == path) else {
            continue;
        };
        let size = entry.header().size()?;
        if !entry.header().entry_type().is_file() || size > MEMBER_LIMIT {
            bail!("invalid tmd member: {path}");
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes)?;
        found[slot] = Some(bytes);
    }
    let [Some(tmd), Some(license), Some(notices_md)] = found else {
        bail!("the tmd archive lacks one of {names:?}");
    };
    let payload = Payload {
        tmd,
        license,
        notices: notices_md,
    };
    write_payload(
        &payload,
        &format!("Archive SHA-256: {digest}"),
        binaries,
        notices,
    )
}

pub(crate) fn write_payload(
    payload: &Payload,
    provenance: &str,
    binaries: &Path,
    notices: &Path,
) -> Result<()> {
    std::fs::create_dir_all(binaries).with_context(|| binaries.display().to_string())?;
    std::fs::create_dir_all(notices).with_context(|| notices.display().to_string())?;
    let tmd = binaries.join("tmd");
    std::fs::write(&tmd, &payload.tmd).with_context(|| tmd.display().to_string())?;
    std::fs::set_permissions(&tmd, std::fs::Permissions::from_mode(0o755))
        .with_context(|| tmd.display().to_string())?;
    let write = |name: &str, data: &[u8]| {
        let path = notices.join(name);
        std::fs::write(&path, data).with_context(|| path.display().to_string())
    };
    write("tmd-LICENSE.txt", &payload.license)?;
    write("tmd-THIRD-PARTY-NOTICES.md", &payload.notices)?;
    write(
        "tmd-VERSION.txt",
        format!("tmd {VERSION}\nhttps://github.com/jtnk/tmd\n{provenance}\n").as_bytes(),
    )
}

/// The body of a successful HTTPS GET, read up to 64 MiB and one byte.
fn download(url: &str) -> Result<Vec<u8>> {
    use std::io::Read as _;
    let mut child = std::process::Command::new("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
        ])
        .args([
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "60",
        ])
        .args(["--speed-time", "60", "--speed-limit", "1", "--", url])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .context("curl")?;
    let mut body = Vec::new();
    if let Some(out) = child.stdout.take() {
        out.take(MAX_ARCHIVE_SIZE + 1).read_to_end(&mut body)?;
    }
    let status = child.wait()?;
    if !status.success() && body.len() <= usize::try_from(MAX_ARCHIVE_SIZE).unwrap_or(usize::MAX) {
        bail!("downloading {url} failed ({status})");
    }
    Ok(body)
}

fn curl_version(text: &str) -> Option<(u64, u64, u64)> {
    let found = Regex::new(r"\Acurl ([0-9]+)\.([0-9]+)\.([0-9]+)(?:\s|$)")
        .ok()?
        .captures(text)?;
    let n = |i: usize| found[i].parse().ok();
    Some((n(1)?, n(2)?, n(3)?))
}

pub(crate) fn require_bounded_curl(run: &mut dyn Runner) -> Result<()> {
    let cmd = Cmd::new(&["curl", "--disable", "--version"])
        .check()
        .capture()
        .timeout(10);
    match curl_version(&run_cmd(run, &cmd)?.stdout) {
        None => bail!("tmd mirror download needs curl >= 8.4.0; unrecognized version"),
        Some(v) if v < (8, 4, 0) => {
            bail!("tmd mirror download needs curl >= 8.4.0 to bound unknown-length transfers")
        }
        Some(_) => Ok(()),
    }
}

fn matches(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).is_ok_and(|p| p.is_match(text))
}

pub(crate) fn seed_aro_cache(run: &mut dyn Runner, pins: &Pins, global_cache: &Path) -> Result<()> {
    if !matches(
        r"^https://deps\.files\.ghostty\.org/aro-[0-9a-f]{40}\.tar\.gz$",
        &pins.aro_url,
    ) {
        bail!("invalid aro mirror URL");
    }
    if !matches(r"^aro-0\.0\.0-[A-Za-z0-9_-]{44}$", &pins.aro_hash) {
        bail!("invalid aro package hash");
    }
    // Before 8.4, --max-filesize cannot bound unknown-length responses. Reserve
    // 10s for this check and 110s for transfer, within the original 120s stage.
    require_bounded_curl(run)?;
    let archive = global_cache
        .join("p")
        .join(format!("{}.tar.gz", pins.aro_hash));
    let parent = global_cache.join("p");
    std::fs::create_dir_all(&parent).with_context(|| parent.display().to_string())?;
    // Keep the original archive untrusted in the compressed cache. Zig verifies
    // its canonical package hash before configuring a build.
    // A separate `zig build --fetch` would cold-compile Maker in this 120s stage.
    let max = pins.max_archive_size.to_string();
    let output = archive.display().to_string();
    let cmd = Cmd::new(&[
        "curl",
        "--disable",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "20",
        "--max-time",
        "110",
        "--max-filesize",
        &max,
        "--output",
        &output,
        "--",
        &pins.aro_url,
    ])
    .check()
    .timeout(110);
    run_cmd(run, &cmd)?;
    if std::fs::metadata(&archive)
        .with_context(|| archive.display().to_string())?
        .len()
        > pins.max_archive_size
    {
        bail!("aro archive exceeds size limit");
    }
    Ok(())
}

pub(crate) fn zig_version(repo: &Path) -> Result<String> {
    #[derive(serde::Deserialize)]
    struct Toolchain {
        version: String,
    }
    let path = repo.join(".config/zig-toolchain.json");
    let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    let toolchain: Toolchain =
        serde_json::from_str(&text).with_context(|| path.display().to_string())?;
    Ok(toolchain.version)
}

pub(crate) fn build_macos(
    run: &mut dyn Runner,
    pins: &Pins,
    data: &[u8],
    binaries: &Path,
    notices: &Path,
) -> Result<()> {
    // Upstream's macOS archive requires 15; Phux still supports 14. Build the
    // immutable release source for our floor, never rewrite a Mach-O load command.
    if sha256_hex(data) != pins.source_sha256 {
        bail!("tmd source checksum mismatch");
    }
    let zig = zig_version(&crate::paths::repo())?;
    let cmd = Cmd::new(&["zig", "version"]).check().capture().timeout(10);
    let actual = run_cmd(run, &cmd)?;
    if actual.stdout.trim() != zig {
        bail!("tmd needs the repository's Zig {zig}");
    }
    let temporary = tempfile::Builder::new()
        .prefix("phux-tmd-build-")
        .tempdir()?;
    tar::Archive::new(flate2::read::GzDecoder::new(data)).unpack(temporary.path())?;
    let source = temporary.path().join(format!("tmd-{SOURCE_REV}"));
    // Avoid translate_c's failing Codeberg fetch using Ghostty's identical
    // aro package. Never seed an unpacked directory: Zig trusts those.
    let global_cache = temporary.path().join("zig-global-cache");
    seed_aro_cache(run, pins, &global_cache)?;
    // Keep this private package root relative to source: Zig 0.17 rejects
    // transitive .path dependencies when --pkg-dir is an absolute path.
    let target = format!("-Dtarget={MACOS_TARGET}");
    let cache = temporary.path().join("zig-cache").display().to_string();
    let cmd = Cmd::new(&[
        "zig",
        "build",
        "--release=small",
        &target,
        "--pkg-dir",
        "zig-pkg",
        "--cache-dir",
        &cache,
    ])
    .cwd(&source)
    .env("ZIG_GLOBAL_CACHE_DIR", global_cache.display().to_string())
    .check()
    .timeout(600);
    run_cmd(run, &cmd)?;
    let read = |path: PathBuf| std::fs::read(&path).with_context(|| path.display().to_string());
    let payload = Payload {
        tmd: read(source.join("zig-out/bin/tmd"))?,
        license: read(source.join("LICENSE"))?,
        notices: read(source.join("THIRD_PARTY_NOTICES.md"))?,
    };
    let provenance = format!(
        "Source: {SOURCE_REV}\nSource SHA-256: {}\nZig: {zig}\nTarget: {MACOS_TARGET}",
        pins.source_sha256
    );
    write_payload(&payload, &provenance, binaries, notices)
}

/// This host as Python's `platform.system()` and `platform.machine()`.
pub(crate) fn host() -> (String, String) {
    let system = match std::env::consts::OS {
        "macos" => "Darwin",
        "linux" => "Linux",
        other => other,
    };
    let machine = match (system, std::env::consts::ARCH) {
        ("Darwin", "aarch64") => "arm64",
        (_, arch) => arch,
    };
    (system.to_owned(), machine.to_owned())
}

/// `build_macos` with its pins and runner bound: source, binaries, notices.
pub(crate) type BuildMacos<'a> = dyn FnMut(&[u8], &Path, &Path) -> Result<()> + 'a;

/// What `main` reaches outside itself; tests substitute each part.
pub(crate) struct Host<'a> {
    pub(crate) platform: (String, String),
    pub(crate) download: &'a mut dyn FnMut(&str) -> Result<Vec<u8>>,
    pub(crate) build_macos: &'a mut BuildMacos<'a>,
    pub(crate) run: &'a mut dyn Runner,
}

pub(crate) fn bundle(host: &mut Host<'_>, binaries: &Path, notices: &Path) -> Result<()> {
    let binaries = crate::paths::resolve(binaries);
    if host.platform == ("Darwin".to_owned(), "arm64".to_owned()) {
        let data = (host.download)(&format!(
            "https://github.com/jtnk/tmd/archive/{SOURCE_REV}.tar.gz"
        ))?;
        (host.build_macos)(&data, &binaries, notices)?;
    } else {
        let (system, machine) = (&host.platform.0, &host.platform.1);
        let Some((_, (target, digest))) = DIGESTS
            .iter()
            .find(|((s, m), _)| s == system && m == machine)
        else {
            bail!("no tmd release is pinned for {system} {machine}");
        };
        let url =
            format!("https://github.com/jtnk/tmd/releases/download/v{VERSION}/tmd-{target}.tar.gz");
        let data = (host.download)(&url)?;
        unpack(&data, digest, &binaries, notices)?;
    }
    let binary = binaries.join("tmd").display().to_string();
    let cmd = Cmd::new(&[binary.as_str(), "--version"])
        .check()
        .capture()
        .timeout(5);
    let version = run_cmd(host.run, &cmd)?;
    if version.stdout.trim() != format!("tmd {VERSION}") {
        bail!("bundled tmd version mismatch");
    }
    let cmd = Cmd::new(&[
        binary.as_str(),
        "--print",
        "--no-images",
        "--plain-headings",
        "--width",
        "60",
    ])
    .input("# Pancakes\n\nWhisk until **smooth**.\n")
    .check()
    .capture()
    .timeout(5);
    let sample = run_cmd(host.run, &cmd)?;
    if !sample.stdout.contains("Whisk until smooth.") || sample.stdout.contains("**") {
        bail!("bundled tmd cannot render Markdown");
    }
    Ok(())
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let [binaries, notices] = args else {
        bail!(crate::cli::Usage(
            "usage: cargo xtask bundle-tmd BINARIES_DIR NOTICES_DIR"
        ));
    };
    let pins = Pins::default();
    let mut download = download;
    let mut build = |data: &[u8], binaries: &Path, notices: &Path| {
        build_macos(&mut System, &pins, data, binaries, notices)
    };
    let mut host = Host {
        platform: host(),
        download: &mut download,
        build_macos: &mut build,
        run: &mut System,
    };
    bundle(&mut host, Path::new(binaries), Path::new(notices))?;
    Ok(0)
}
