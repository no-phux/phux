//! The Android app: `android build`.
//!
//! Builds the kit a distributing Android project packages: the phone app's
//! shared library per ABI, Rune's Android host sources (`dev.rune.*`, from
//! the locked Rune checkout) and the app's manifest. The kit carries no
//! identity, signing or version: the distributor's Gradle build supplies
//! those, as phux-mobile's does for the Play record.
//!
//! It still links libghostty, on purpose: Blood builds no static library for
//! Android, and nothing for `x86_64` Android (blood/engine/README.md).
//!
//! ```text
//! cargo xtask android build [--release] [--abi ABI]... --out DIR
//! DIR/jniLibs/<abi>/libphux_rune_android.so
//! DIR/java/dev/rune/*.kt
//! DIR/java/dev/phux/phone/ShareActivity.java
//! DIR/assets/phone/{index.html,phux.wasm,...}
//! DIR/AndroidManifest.xml
//! DIR/proguard-rules.pro
//! DIR/assets/{LICENSE,NOTICE,THIRD-PARTY-NOTICES.txt}
//! DIR/kit.json
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::cli::Usage;
use crate::paths;

const USAGE: &str =
    "usage: cargo xtask android build [--release] [--abi arm64-v8a|x86_64]... --out DIR";

/// The library Rune's `RuneActivity` loads (`dev.rune.lib_name`).
const LIBRARY: &str = "libphux_rune_android.so";
/// The package that builds it.
const PACKAGE: &str = "phux-rune-android";
/// Rune's Android host targets API 26 and up; the linker's API level must
/// not be newer than the manifest's minimum.
const MIN_API: u32 = 26;

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("build") => {
            let options = Options::parse(args)?;
            build(&options)?;
            Ok(0)
        }
        _ => Err(Usage(USAGE).into()),
    }
}

/// An Android ABI this app ships, and its Rust target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Abi {
    Arm64,
    X86_64,
}

impl Abi {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "arm64-v8a" => Ok(Self::Arm64),
            "x86_64" => Ok(Self::X86_64),
            _ => bail!("unsupported ABI {name}: arm64-v8a or x86_64"),
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    pub(crate) const fn triple(self) -> &'static str {
        match self {
            Self::Arm64 => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub release: bool,
    pub abis: Vec<Abi>,
    pub out: PathBuf,
}

impl Options {
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut release = false;
        let mut abis = Vec::new();
        let mut out = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--release" => release = true,
                "--abi" => {
                    let name = args.next().ok_or(Usage(USAGE))?;
                    let abi = Abi::parse(&name)?;
                    if !abis.contains(&abi) {
                        abis.push(abi);
                    }
                }
                "--out" => out = Some(PathBuf::from(args.next().ok_or(Usage(USAGE))?)),
                _ => return Err(Usage(USAGE).into()),
            }
        }
        if abis.is_empty() {
            abis = vec![Abi::Arm64, Abi::X86_64];
        }
        let out = out.ok_or(Usage(USAGE))?;
        Ok(Self { release, abis, out })
    }
}

fn build(options: &Options) -> Result<()> {
    let ndk = ndk()?;
    let out = paths::resolve(&options.out);
    clear(&out)?;
    let metadata = metadata()?;
    let target_dir = metadata["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .context("cargo metadata named no target directory")?;
    for abi in &options.abis {
        let library = compile(&ndk, &target_dir, *abi, options.release)?;
        let dest = out.join("jniLibs").join(abi.name());
        fs::create_dir_all(&dest)?;
        fs::copy(&library, dest.join(LIBRARY))
            .with_context(|| format!("copying {}", library.display()))?;
    }
    let host = rune_android_dir(&metadata)?;
    copy_tree(&host.join("src/main/java"), &out.join("java"))?;
    fs::copy(
        host.join("proguard-rules.pro"),
        out.join("proguard-rules.pro"),
    )
    .context("copying Rune's proguard rules")?;
    fs::copy(
        paths::rune().join("android/AndroidManifest.xml"),
        out.join("AndroidManifest.xml"),
    )
    .context("copying the app manifest")?;
    notices(&out.join("assets"), &options.abis)?;
    shared_sessions(&out)?;
    let kit = serde_json::json!({
        "schema": 1,
        "library": LIBRARY,
        "abis": options.abis.iter().map(|abi| abi.name()).collect::<Vec<_>>(),
        "release": options.release,
        "min_sdk": MIN_API,
    });
    fs::write(out.join("kit.json"), serde_json::to_vec_pretty(&kit)?)?;
    println!("{}", out.display());
    Ok(())
}

/// Both ABIs run the Blood web client for share links. Keep the kit incomplete
/// until the app has both its local page and the activity that opens it.
fn shared_sessions(out: &Path) -> Result<()> {
    let android = paths::rune().join("android");
    let host = out.join("java/dev/phux/phone");
    fs::create_dir_all(&host)?;
    fs::copy(
        android.join("ShareActivity.java"),
        host.join("ShareActivity.java"),
    )?;
    let status = Command::new("bun")
        .current_dir(paths::repo())
        .arg(android.join("install.ts"))
        .arg(out)
        .status()
        .context("building the Android share client")?;
    if !status.success() {
        bail!("building the Android share client failed ({status})");
    }
    Ok(())
}

/// Empty `out` for a fresh kit. Only an earlier kit (it holds `kit.json`)
/// or an empty directory is cleared: a mistyped `--out` must not wipe a
/// directory that holds anything else.
fn clear(out: &Path) -> Result<()> {
    if !out.exists() {
        return Ok(());
    }
    let empty = fs::read_dir(out)
        .with_context(|| format!("reading {}", out.display()))?
        .next()
        .is_none();
    if !empty && !out.join("kit.json").is_file() {
        bail!(
            "{} is not an Android kit (no kit.json); choose an empty or new --out",
            out.display()
        );
    }
    fs::remove_dir_all(out).with_context(|| format!("clearing {}", out.display()))
}

/// Build the library for `abi` into `target_dir` (cargo metadata's, so a
/// relative `CARGO_TARGET_DIR` or a configured `build.target-dir` agree)
/// and return where cargo left it.
fn compile(ndk: &Path, target_dir: &Path, abi: Abi, release: bool) -> Result<PathBuf> {
    let triple = abi.triple();
    let bin = ndk
        .join("toolchains/llvm/prebuilt")
        .join(ndk_host()?)
        .join("bin");
    let clang = bin.join(format!("{triple}{MIN_API}-clang"));
    if !clang.exists() {
        bail!("the NDK at {} has no {}", ndk.display(), clang.display());
    }
    let key = triple.replace('-', "_");
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(paths::rune())
        .args([
            "build",
            "--locked",
            "--package",
            PACKAGE,
            "--target",
            triple,
        ])
        .env(format!("CC_{key}"), &clang)
        .env(
            format!("CXX_{key}"),
            bin.join(format!("{triple}{MIN_API}-clang++")),
        )
        .env(format!("AR_{key}"), bin.join("llvm-ar"))
        .env(format!("RANLIB_{key}"), bin.join("llvm-ranlib"))
        .env(
            format!("CARGO_TARGET_{}_LINKER", key.to_uppercase()),
            &clang,
        )
        .env("ANDROID_NDK_HOME", ndk)
        .env("ANDROID_NDK_ROOT", ndk)
        // An engine named for this host, which the phone cannot link.
        .env_remove(crate::engine::PREFIX);
    if release {
        command.arg("--release");
    }
    let status = command.status().context("running cargo")?;
    if !status.success() {
        bail!("cargo build for {triple} failed ({status})");
    }
    let profile = if release { "release" } else { "debug" };
    let library = target_dir.join(triple).join(profile).join(LIBRARY);
    if !library.exists() {
        bail!("cargo built no {}", library.display());
    }
    Ok(library)
}

/// phux's license, notice and the shipped crates' third-party notices,
/// rendered by the packaging scripts the iOS build uses, from the Android
/// library's own dependency graph.
fn notices(assets: &Path, abis: &[Abi]) -> Result<()> {
    fs::create_dir_all(assets)?;
    let repo = paths::repo();
    for name in ["LICENSE", "NOTICE"] {
        fs::copy(repo.join(name), assets.join(name)).with_context(|| format!("copying {name}"))?;
    }
    let triple = abis.first().map_or(Abi::Arm64.triple(), |abi| abi.triple());
    let manifest = paths::rune().join("android/Cargo.toml");
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args([
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            triple,
        ])
        .arg("--manifest-path")
        .arg(&manifest)
        .output()
        .context("running cargo metadata for notices")?;
    if !output.status.success() {
        bail!("cargo metadata for notices failed ({})", output.status);
    }
    let metadata = assets.with_file_name("notice-metadata.json");
    fs::write(&metadata, &output.stdout)?;
    let script = |name: &str| serde_json::to_string(&paths::rune().join("scripts").join(name));
    let (renderer, reader) = (script("third-party.ts")?, script("notice-texts.ts")?);
    let program = format!(
        "
import {{ canonicalLicenses, renderNotices, shippedCrates }} from {renderer};
import {{ identityNotices, runeNoticeReader }} from {reader};
const crates = shippedCrates(await Bun.file(process.argv[1]).text());
if (!crates.some(c => c.name === '{PACKAGE}')) throw new Error('missing Android library notices');
const read = runeNoticeReader(crates, canonicalLicenses());
process.stdout.write(renderNotices(crates, read, 'phux') + identityNotices());
"
    );
    let ran = Command::new("bun")
        .args(["-e", &program])
        .arg(&metadata)
        .output();
    // Out of the kit whether or not bun ran.
    fs::remove_file(&metadata)?;
    let notices = ran.context("running bun for the third-party notices")?;
    if !notices.status.success() || notices.stdout.iter().all(u8::is_ascii_whitespace) {
        bail!(
            "rendering third-party notices failed: {}",
            String::from_utf8_lossy(&notices.stderr)
        );
    }
    fs::write(assets.join("THIRD-PARTY-NOTICES.txt"), notices.stdout)?;
    Ok(())
}

/// The NDK: `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT`, or the newest under the
/// SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Library/Android/sdk`).
fn ndk() -> Result<PathBuf> {
    for name in [
        "ANDROID_NDK_HOME",
        "ANDROID_NDK_ROOT",
        "ANDROID_NDK_LATEST_HOME",
    ] {
        if let Some(dir) = std::env::var_os(name).filter(|dir| !dir.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
    }
    let sdks = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .into_iter()
        .filter_map(std::env::var_os)
        .chain(std::env::var_os("HOME").map(|home| {
            let mut sdk = home;
            sdk.push("/Library/Android/sdk");
            sdk
        }));
    for sdk in sdks {
        if let Some(ndk) = newest_ndk(&Path::new(&sdk).join("ndk")) {
            return Ok(ndk);
        }
    }
    bail!("no Android NDK: set ANDROID_NDK_HOME or install one under $ANDROID_HOME/ndk")
}

/// The highest-versioned NDK in `dir`, by its numeric version.
pub(crate) fn newest_ndk(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version: Vec<u64> = name
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            Some((version, entry.path()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, path)| path)
}

/// The NDK's prebuilt toolchain directory for this machine. The macOS NDK
/// ships one universal toolchain under `darwin-x86_64`.
fn ndk_host() -> Result<&'static str> {
    if cfg!(target_os = "macos") {
        Ok("darwin-x86_64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Ok("linux-x86_64")
    } else {
        bail!("no Android NDK toolchain for this host")
    }
}

/// The Rune client workspace's cargo metadata.
fn metadata() -> Result<serde_json::Value> {
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(paths::rune())
        .args(["metadata", "--locked", "--format-version", "1"])
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed ({})", output.status);
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// `crates/rune/android` in the Rune checkout this build locks.
fn rune_android_dir(metadata: &serde_json::Value) -> Result<PathBuf> {
    rune_manifest(metadata)
        .and_then(|manifest| Some(Path::new(manifest).parent()?.join("android")))
        .filter(|dir| dir.join("src/main/java/dev/rune").is_dir())
        .context("the locked Rune checkout has no Android host sources")
}

/// The `rune` package's manifest path in cargo metadata.
pub(crate) fn rune_manifest(metadata: &serde_json::Value) -> Option<&str> {
    metadata["packages"]
        .as_array()?
        .iter()
        .find(|package| package["name"] == "rune")
        .and_then(|package| package["manifest_path"].as_str())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &str) -> Vec<String> {
        words.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn both_abis_by_default_and_each_once() {
        let options = Options::parse(args("--out kit")).unwrap();
        assert_eq!(options.abis, [Abi::Arm64, Abi::X86_64]);
        assert!(!options.release);
        let options = Options::parse(args("--release --abi x86_64 --abi x86_64 --out k")).unwrap();
        assert_eq!(options.abis, [Abi::X86_64]);
        assert!(options.release);
    }

    #[test]
    fn refuses_what_it_cannot_build() {
        assert!(Options::parse(args("--abi armeabi-v7a --out k")).is_err());
        assert!(Options::parse(args("--release")).is_err(), "no --out");
        assert!(Options::parse(args("--out k --strip")).is_err());
    }

    #[test]
    fn newest_ndk_compares_versions_numerically() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["9.1.1", "28.2.13676358", "27.0.12077973", "notes"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let newest = newest_ndk(dir.path()).unwrap();
        assert_eq!(newest.file_name().unwrap(), "28.2.13676358");
    }

    #[test]
    fn finds_rune_in_metadata() {
        let metadata = serde_json::json!({"packages": [
            {"name": "rune-text", "manifest_path": "/x/crates/rune-text/Cargo.toml"},
            {"name": "rune", "manifest_path": "/x/crates/rune/Cargo.toml"},
        ]});
        assert_eq!(rune_manifest(&metadata), Some("/x/crates/rune/Cargo.toml"));
    }

    #[test]
    #[ignore = "compiles the Blood web client with the host LLVM toolchain"]
    fn both_abis_have_the_same_offline_share_client() {
        let kit = tempfile::tempdir().unwrap();
        shared_sessions(kit.path()).unwrap();
        for name in [
            "java/dev/phux/phone/ShareActivity.java",
            "assets/phone/index.html",
            "assets/phone/phux.js",
            "assets/phone/phone.js",
            "assets/phone/phux.wasm",
        ] {
            assert!(kit.path().join(name).is_file(), "{name}");
        }
        let js = fs::read_to_string(kit.path().join("assets/phone/phux.js")).unwrap();
        assert!(js.contains("globalThis.phuxInvite"));
        assert!(!js.contains("location.href"));
    }

    #[test]
    fn out_is_cleared_only_when_it_is_a_kit_or_empty() {
        let root = std::env::temp_dir().join(format!("phux-android-out-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        clear(&root.join("absent")).unwrap();

        let empty = root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        clear(&empty).unwrap();
        assert!(!empty.exists());

        let kit = root.join("kit");
        fs::create_dir_all(kit.join("jniLibs")).unwrap();
        fs::write(kit.join("kit.json"), "{}").unwrap();
        clear(&kit).unwrap();
        assert!(!kit.exists());

        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("notes.txt"), "keep").unwrap();
        assert!(clear(&other).is_err());
        assert!(other.join("notes.txt").is_file(), "nothing was removed");
        let _ = fs::remove_dir_all(&root);
    }
}
