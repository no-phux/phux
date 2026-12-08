//! The Mac app's Shortcuts actions: `macos/Intents/PhuxIntents.swift`,
//! compiled to an object that the app's executable links, and the App
//! Intents metadata (`Contents/Resources/Metadata.appintents`) Xcode would
//! write, without an Xcode project; as `ios build` does for the phone.
//! Without the metadata the system never sees the actions.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::ios::build::PROTOCOLS;
use crate::process::{Cmd, Runner};

/// The Swift module, as the metadata names it.
const MODULE: &str = "PhuxRune";
/// `LSMinimumSystemVersion` in packaging/Info.plist.
pub(super) const MIN_MACOS: &str = "14.0";
const TARGET: &str = "arm64-apple-macos14.0";
/// What the metadata must list: each action the Swift file declares.
pub(super) const ACTIONS: [&str; 3] = ["RunCommandIntent", "NewSessionIntent", "ShowSessionIntent"];

/// What compiling the actions left for linking and for the metadata.
#[derive(Debug)]
pub(super) struct Intents {
    pub object: PathBuf,
    source: PathBuf,
    consts: PathBuf,
    sdk: String,
    toolchain: PathBuf,
    out: PathBuf,
}

/// `argv` for Apple's tools: this environment without a Nix shell's
/// `SDKROOT` and `DEVELOPER_DIR`, which name an SDK with no Swift library.
fn apple(argv: &[&str]) -> Cmd {
    let mut cmd = Cmd::new(argv).check().capture();
    cmd.clear_env = true;
    cmd.env = std::env::vars()
        .filter(|(key, _)| key != "SDKROOT" && key != "DEVELOPER_DIR")
        .collect();
    cmd
}

fn read(runner: &mut impl Runner, argv: &[&str]) -> Result<String> {
    Ok(runner.must(&apple(argv))?.stdout.trim().to_owned())
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// Compile the actions into `out`: an object, and the constant values the
/// metadata processor reads.
pub(super) fn compile(runner: &mut impl Runner, rune: &Path, out: &Path) -> Result<Intents> {
    std::fs::create_dir_all(out)?;
    let source = rune.join("macos/Intents/PhuxIntents.swift");
    let sdk = read(
        runner,
        &["/usr/bin/xcrun", "--sdk", "macosx", "--show-sdk-path"],
    )?;
    let swiftc = read(
        runner,
        &["/usr/bin/xcrun", "--sdk", "macosx", "--find", "swiftc"],
    )?;
    let toolchain = Path::new(&swiftc)
        .ancestors()
        .nth(3)
        .context("unknown swiftc")?
        .to_path_buf();
    let protocols = out.join("app-intents-protocols.json");
    let names: Vec<&str> = PROTOCOLS.split_whitespace().collect();
    std::fs::write(&protocols, serde_json::to_vec(&names)?)?;
    let (object, consts) = (
        out.join("PhuxIntents.o"),
        out.join("PhuxIntents.swiftconstvalues"),
    );
    let argv = [
        "/usr/bin/xcrun",
        "--sdk",
        "macosx",
        "swiftc",
        "-swift-version",
        "6",
        "-strict-concurrency=complete",
        "-warnings-as-errors",
        "-target",
        TARGET,
        "-sdk",
        &sdk,
        "-module-name",
        MODULE,
        "-parse-as-library",
        "-wmo",
        "-O",
        "-c",
        &text(&source),
        "-o",
        &text(&object),
        "-emit-const-values-path",
        &text(&consts),
        "-Xfrontend",
        "-const-gather-protocols-file",
        "-Xfrontend",
        &text(&protocols),
    ];
    runner.must(&apple(&argv).timeout(600))?;
    Ok(Intents {
        object,
        source,
        consts,
        sdk,
        toolchain,
        out: out.to_path_buf(),
    })
}

/// What the executable's link adds: the object, the Swift runtime the OS
/// ships (`/usr/lib/swift`), the toolchain's back-deployment shims, and the
/// SDK's frameworks (`AppIntents`), where a Nix shell's older SDK has none.
pub(super) fn link_args(intents: &Intents) -> Vec<String> {
    let swift = intents.toolchain.join("usr/lib/swift/macosx");
    [
        text(&intents.object),
        format!("-L{}/usr/lib/swift", intents.sdk),
        format!("-L{}", text(&swift)),
        "-Wl,-rpath,/usr/lib/swift".to_owned(),
        format!("-F{}/System/Library/Frameworks", intents.sdk),
    ]
    .into_iter()
    .flat_map(|arg| ["-C".to_owned(), format!("link-arg={arg}")])
    .collect()
}

/// Write `Metadata.appintents` into `resources` from the linked `binary`,
/// and check it lists every action.
pub(super) fn metadata(
    runner: &mut impl Runner,
    intents: &Intents,
    binary: &Path,
    resources: &Path,
) -> Result<()> {
    let sources = intents.out.join("app-intents-sources.txt");
    std::fs::write(&sources, text(&intents.source) + "\n")?;
    let consts = intents.out.join("app-intents-consts.txt");
    std::fs::write(&consts, text(&intents.consts) + "\n")?;
    let xcode = read(runner, &["/usr/bin/xcodebuild", "-version"])?;
    let version = xcode
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().last())
        .context("no Xcode version")?
        .to_owned();
    let argv = [
        "/usr/bin/xcrun",
        "appintentsmetadataprocessor",
        "--output",
        &text(resources),
        "--toolchain-dir",
        &text(&intents.toolchain),
        "--module-name",
        MODULE,
        "--sdk-root",
        &intents.sdk,
        "--xcode-version",
        &version,
        "--platform-family",
        "macOS",
        "--deployment-target",
        MIN_MACOS,
        "--target-triple",
        TARGET,
        "--binary-file",
        &text(binary),
        "--source-file-list",
        &text(&sources),
        "--swift-const-vals-list",
        &text(&consts),
        "--force",
    ];
    runner.must(&apple(&argv).timeout(300))?;
    let actions = resources.join("Metadata.appintents/extract.actionsdata");
    let listed = std::fs::read_to_string(&actions).with_context(|| {
        format!(
            "the App Intents metadata was not written: {}",
            text(&actions)
        )
    })?;
    for action in ACTIONS {
        if !listed.contains(action) {
            bail!("the App Intents metadata does not list {action}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
