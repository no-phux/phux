//! The Android app: `android build`.
//!
//! Builds the kit a distributing Android project packages: the phone app's
//! native transport per ABI, Java activities, Blood WebAssembly and the
//! app's manifest. The kit carries no
//! identity, signing or version: the distributor's Gradle build supplies
//! those, as phux-mobile's does for the Play record.
//!
//! ```text
//! cargo xtask android build [--release] [--abi ABI]... --out DIR
//! DIR/jniLibs/<abi>/libphux_rune_android.so
//! DIR/java/dev/phux/phone/*.java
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

/// Preserve the distribution kit's library name.
const LIBRARY: &str = "libphux_rune_android.so";
/// The package that builds it.
const PACKAGE: &str = "phux-rune-android";
/// The Android host targets API 26 and up; the linker's API level must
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
    fs::write(
        out.join("proguard-rules.pro"),
        "-keep class dev.phux.phone.PhoneActivity { native <methods>; }\n",
    )?;
    fs::copy(
        paths::rune().join("android/AndroidManifest.xml"),
        out.join("AndroidManifest.xml"),
    )
    .context("copying the app manifest")?;
    notices(&out.join("assets"), &options.abis)?;
    shared_sessions(&out, &ndk)?;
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

/// Both ABIs get paired and guest pages. Arm64 also gets the native workspace.
fn shared_sessions(out: &Path, ndk: &Path) -> Result<()> {
    let android = paths::rune().join("android");
    let host = out.join("java/dev/phux/phone");
    fs::create_dir_all(&host)?;
    for name in [
        "ShareActivity.java",
        "PhoneActivity.java",
        "Session.java",
        "Computers.java",
        "UsedLinks.java",
    ] {
        fs::copy(android.join(name), host.join(name))?;
    }
    let status = Command::new("bun")
        .current_dir(paths::repo())
        .arg(android.join("install.ts"))
        .env("ANDROID_NDK_HOME", ndk)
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
        .env("ANDROID_NDK_ROOT", ndk);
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
import {{ canonicalLicenses, noticeTexts, renderNotices, shippedCrates }} from {renderer};
import {{ engineNotice }} from {reader};
const crates = shippedCrates(await Bun.file(process.argv[1]).text());
if (!crates.some(c => c.name === '{PACKAGE}')) throw new Error('missing Android library notices');
if (crates.some(c => c.name === 'rune' || c.name === 'phux-rune')) throw new Error('unexpected Android UI dependency');
const canonical = canonicalLicenses();
process.stdout.write(renderNotices(crates, c => noticeTexts(c, canonical), 'phux') + engineNotice());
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
    #[ignore = "compiles the Blood web client with the host LLVM toolchain"]
    fn both_abis_have_the_same_offline_share_client() {
        let kit = tempfile::tempdir().unwrap();
        // A kit built for x86 alone must not attempt an arm64 NDK link.
        fs::create_dir_all(kit.path().join("jniLibs/x86_64")).unwrap();
        shared_sessions(kit.path(), &kit.path().join("absent-ndk")).unwrap();
        assert!(!kit.path().join("jniLibs/arm64-v8a").exists());
        for name in [
            "java/dev/phux/phone/Workspace.java",
            "java/dev/phux/phone/ChordKey.java",
            "java/dev/phux/phone/Clip.java",
            "java/org/bloodlang/ui/BloodView.java",
            "java/dev/phux/phone/ShareActivity.java",
            "java/dev/phux/phone/PhoneActivity.java",
            "java/dev/phux/phone/Computers.java",
            "java/dev/phux/phone/UsedLinks.java",
            "java/dev/phux/phone/Session.java",
            "assets/phone/paired.html",
            "assets/phone/paired.js",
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
        let paired = fs::read_to_string(kit.path().join("assets/phone/paired.js")).unwrap();
        assert!(paired.contains(":dial") && paired.contains("phux_open"));
        assert!(!paired.contains("WebSocket") && !paired.contains("phuxInvite"));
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
