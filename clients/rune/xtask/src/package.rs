//! Build and package the phux app for this host.
//!
//! ```text
//! cargo xtask package VERSION OUT_DIR [APP_DIR]
//! ```
//!
//! macOS: `Phux.app`, ad-hoc signed, zipped as
//! phux-rune-VERSION-macos-arm64.zip. Inside the zip the app is still named
//! `Phux Rune.app` (`ARCHIVED_APP`): installed releases unpack that name.
//! With `APP_DIR` the app is also left there, under the zip's name, for
//! packaging/sign-macos-desktop.sh: releases replace the ad-hoc zip with its
//! output (Developer ID, notarized, stapled), a zip it names after the
//! directory it is given, and add the download DMG beside, where the script
//! names the app by its `CFBundleName`, `Phux.app`. The app links its
//! Shortcuts actions and carries their App Intents metadata (`intents`).
//! Linux: phux-rune-VERSION-linux-ARCH.tar.gz with the binary, README, licenses, and the menu entry and icon the installer registers.
//! Each archive gets a `.sha256` beside it. `PHUX_RUNE_FEATURES` names
//! extra Cargo features (`plugin-ui`); the shipping graph already links
//! `opencode-view`, and the notices follow the same graph. The terminal
//! engine is phux's own, in Blood (`crate::engine`).

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};

use crate::process::{Cmd, Runner as _, System};

mod artifact;
mod intents;
#[cfg(test)]
mod tests;

/// The app's directory on a Mac.
pub(crate) const APP: &str = "Phux.app";
/// Its directory inside the macOS release zip. Updaters from before the
/// rename unpack exactly this name and fail on any other, so the zip keeps
/// it; the app's next update lands it as `APP` (clients/rune/UPDATES.md).
pub(crate) const ARCHIVED_APP: &str = "Phux Rune.app";

/// Where `APP_DIR` holds the app for the release's signing step. That step
/// zips the directory it is given under its own name, and that zip is the one
/// installed apps update from, so the directory carries `ARCHIVED_APP`.
fn signing_input(keep: &Path) -> PathBuf {
    keep.join(ARCHIVED_APP)
}

const USAGE: &str = "usage: cargo xtask package VERSION OUT_DIR [APP_DIR]";

/// Run `argv` to completion, its output inherited; fail on a nonzero status.
fn sh<S: AsRef<str>>(argv: &[S]) -> Result<()> {
    System.must(&Cmd::new(argv).check()).map(drop)
}

/// Run `argv` with its stdout discarded (`>/dev/null`).
fn quiet<S: AsRef<str>>(argv: &[S]) -> Result<()> {
    System.must(&Cmd::new(argv).check().capture()).map(drop)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let to = if to.is_dir() {
        to.join(from.file_name().unwrap_or_default())
    } else {
        to.to_path_buf()
    };
    std::fs::copy(from, &to)
        .map_err(|e| anyhow!(format!("cp {} {}: {e}", from.display(), to.display())))?;
    Ok(())
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

const BUNDLED: &str = "THIRD-PARTY-NOTICES.txt";

/// The licenses and the third-party notice for `target`, into `dir`.
fn notices(rune: &Path, repo: &Path, features: &str, target: &str, dir: &Path) -> Result<()> {
    copy(&repo.join("LICENSE"), dir)?;
    let mut fonts: Vec<PathBuf> = std::fs::read_dir(rune.join("assets/fonts"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with("-OFL.txt"))
        })
        .collect();
    fonts.sort();
    for font in fonts {
        copy(&font, dir)?;
    }
    let script = path(&rune.join("scripts/notices.ts"));
    let out = System.must(
        &Cmd::new(&["bun", script.as_str(), target, features])
            .check()
            .capture(),
    )?;
    if !out.stderr.is_empty() {
        eprint!("{}", out.stderr);
    }
    write_notices(repo, dir, &out.stdout)
}

fn write_notices(repo: &Path, dir: &Path, payload: &str) -> Result<()> {
    let notice = std::fs::read_to_string(repo.join("NOTICE"))?;
    std::fs::write(dir.join(BUNDLED), payload)?;
    std::fs::write(
        dir.join("NOTICE"),
        notice.replace("THIRD-PARTY-NOTICES.md", BUNDLED),
    )?;
    Ok(())
}

#[test]
fn packaged_notice_points_to_the_bundled_licenses() -> Result<()> {
    let repo = crate::paths::repo();
    let dir = tempfile::tempdir()?;
    write_notices(&repo, dir.path(), "license text")?;
    let notice = std::fs::read_to_string(dir.path().join("NOTICE"))?;
    let bundled = "THIRD-PARTY-NOTICES.txt";
    assert!(notice.contains(bundled));
    assert_eq!(
        std::fs::read_to_string(dir.path().join(bundled))?,
        "license text"
    );
    assert_eq!(
        notice.replace(bundled, "THIRD-PARTY-NOTICES.md"),
        std::fs::read_to_string(repo.join("NOTICE"))?
    );
    Ok(())
}

/// Bundle the pinned tmd viewer: the binary into `binaries`, its notices into `notices`.
fn bundle_tmd(binaries: &Path, notices: &Path) -> Result<()> {
    crate::tmd::main(&[path(binaries), path(notices)]).map(drop)
}

/// `shasum -a 256 NAME > NAME.sha256`, in `out`.
fn checksum(out: &Path, archive: &str) -> Result<()> {
    let data = std::fs::read(out.join(archive))?;
    let line = format!("{}  {archive}\n", crate::tmd::sha256_hex(&data));
    std::fs::write(out.join(format!("{archive}.sha256")), line)?;
    Ok(())
}

struct Build {
    version: String,
    out: PathBuf,
    keep: Option<PathBuf>,
    rune: PathBuf,
    repo: PathBuf,
    features: String,
    binary: PathBuf,
    stage: PathBuf,
    /// The compiled Shortcuts actions, on macOS.
    intents: Option<intents::Intents>,
}

impl Build {
    fn macos(&self, machine: &str) -> Result<String> {
        if machine != "arm64" {
            return Err(anyhow!("macOS packages are Apple silicon only"));
        }
        let app = self.stage.join(APP);
        let (macos, resources) = (app.join("Contents/MacOS"), app.join("Contents/Resources"));
        std::fs::create_dir_all(&macos)?;
        std::fs::create_dir_all(&resources)?;
        copy(&self.binary, &macos.join("phux-rune"))?;
        if let Some(actions) = &self.intents {
            intents::metadata(&mut System, actions, &macos.join("phux-rune"), &resources)?;
        }
        notices(
            &self.rune,
            &self.repo,
            &self.features,
            "aarch64-apple-darwin",
            &resources,
        )?;
        crate::engine::noticed(&mut System, &resources.join(BUNDLED), &self.binary)?;
        bundle_tmd(&macos, &resources)?;
        sh(&[
            "codesign",
            "--force",
            "--sign",
            "-",
            "--timestamp=none",
            &path(&macos.join("tmd")),
        ])?;
        // CFBundleVersion takes only dot-separated integers: drop a prerelease.
        let build = self.version.split('-').next().unwrap_or(&self.version);
        let info = std::fs::read_to_string(self.rune.join("packaging/Info.plist"))?
            .replace("@VERSION@", &self.version)
            .replace("@BUILD@", build);
        std::fs::write(app.join("Contents/Info.plist"), info)?;
        // AppleScript's dictionary (OSAScriptingDefinition in the Info.plist),
        // checked as the system will read it.
        crate::qualify::sdef(&self.rune.join("packaging/phux.sdef"), &self.stage)?;
        std::fs::copy(
            self.rune.join("packaging/phux.sdef"),
            resources.join("phux.sdef"),
        )?;
        let iconset = self.stage.join("AppIcon.iconset");
        std::fs::create_dir_all(&iconset)?;
        let icon = path(&self.rune.join("packaging/AppIcon.png"));
        for size in [16u32, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let pixels = (size * scale).to_string();
                let name = path(&iconset.join(format!("icon_{size}x{size}{suffix}.png")));
                quiet(&["sips", "-z", &pixels, &pixels, &icon, "--out", &name])?;
            }
        }
        sh(&[
            "iconutil",
            "-c",
            "icns",
            &path(&iconset),
            "-o",
            &path(&resources.join("AppIcon.icns")),
        ])?;
        sh(&[
            "codesign",
            "--force",
            "--sign",
            "-",
            "--timestamp=none",
            &path(&app),
        ])?;
        sh(&["codesign", "--verify", "--strict", &path(&app)])?;
        let archive = format!("phux-rune-{}-macos-arm64.zip", self.version);
        let zip = self.out.join(&archive);
        if zip.exists() {
            std::fs::remove_file(&zip)?;
        }
        // `--keepParent` names the zip's member after the directory.
        let archived = self.stage.join(ARCHIVED_APP);
        std::fs::rename(&app, &archived)?;
        sh(&[
            "ditto",
            "-c",
            "-k",
            "--keepParent",
            &path(&archived),
            &path(&zip),
        ])?;
        if let Some(keep) = &self.keep {
            std::fs::create_dir_all(keep)?;
            let kept = signing_input(keep);
            if kept.exists() {
                std::fs::remove_dir_all(&kept)?;
            }
            sh(&["ditto", &path(&archived), &path(&kept)])?;
        }
        Ok(archive)
    }

    fn linux(&self, arch: &str) -> Result<String> {
        let name = format!("phux-rune-{}-linux-{arch}", self.version);
        let dir = self.stage.join(&name);
        std::fs::create_dir_all(&dir)?;
        copy(&self.binary, &dir)?;
        copy(&self.rune.join("README.md"), &dir)?;
        copy(&self.rune.join("packaging/sh.phux.rune.desktop"), &dir)?;
        copy(
            &self.rune.join("packaging/AppIcon.png"),
            &dir.join("sh.phux.rune.png"),
        )?;
        notices(
            &self.rune,
            &self.repo,
            &self.features,
            &format!("{arch}-unknown-linux-gnu"),
            &dir,
        )?;
        crate::engine::noticed(&mut System, &dir.join(BUNDLED), &self.binary)?;
        bundle_tmd(&dir, &dir)?;
        // Marks a packaged install: only those update themselves.
        std::fs::write(dir.join("phux-rune.release"), format!("{}\n", self.version))?;
        let archive = format!("{name}.tar.gz");
        sh(&[
            "tar",
            "-C",
            &path(&self.stage),
            "-czf",
            &path(&self.out.join(&archive)),
            &name,
        ])?;
        Ok(archive)
    }
}

/// Link the Shortcuts actions into the executable, built for the app's
/// floor: below macOS 12 the Swift concurrency runtime would be linked by
/// `@rpath`, which a stock Mac doesn't resolve, rather than from the OS.
fn cargo_link(build: &mut Cmd, actions: &intents::Intents) {
    build.argv.push("--".to_owned());
    build.argv.extend(intents::link_args(actions));
    build.env.push((
        "MACOSX_DEPLOYMENT_TARGET".to_owned(),
        intents::MIN_MACOS.to_owned(),
    ));
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let (version, out, keep) = match args {
        [v, o] => (v.clone(), o.clone(), None),
        [v, o, k] => (
            v.clone(),
            o.clone(),
            Some(PathBuf::from(k)).filter(|k| !k.as_os_str().is_empty()),
        ),
        _ => return Err(anyhow!(USAGE)),
    };
    if version.is_empty() || out.is_empty() {
        return Err(anyhow!(USAGE));
    }
    let rune = crate::paths::rune().canonicalize()?;
    let repo = crate::paths::repo();
    std::fs::create_dir_all(&out)?;
    let out = PathBuf::from(&out).canonicalize()?;
    let features = std::env::var("PHUX_RUNE_FEATURES").unwrap_or_default();
    let manifest = path(&rune.join("Cargo.toml"));
    let stage = tempfile::tempdir()?;
    let (system, machine) = crate::tmd::host();
    // The Shortcuts actions are compiled first: the executable links them.
    let actions = match system.as_str() {
        "Darwin" => Some(intents::compile(
            &mut System,
            &rune,
            &stage.path().join("intents"),
        )?),
        _ => None,
    };
    let engine = crate::engine::host(&mut System, &|name| std::env::var_os(name))?;
    crate::engine::check(&engine)?;
    let mut build = artifact::command(&manifest).env(crate::engine::PREFIX, engine);
    if !features.is_empty() {
        build
            .argv
            .extend(["--features".to_owned(), features.clone()]);
    }
    if let Some(actions) = &actions {
        cargo_link(&mut build, actions);
    }
    let binary = artifact::build(build)?;
    let build = Build {
        version,
        out,
        keep,
        binary,
        rune,
        repo,
        features,
        stage: stage.path().to_path_buf(),
        intents: actions,
    };
    let archive = match system.as_str() {
        "Darwin" => build.macos(&machine)?,
        "Linux" => build.linux(&machine)?,
        other => return Err(anyhow!(format!("unsupported host: {other}"))),
    };
    checksum(&build.out, &archive)?;
    println!("{}", build.out.join(&archive).display());
    Ok(0)
}
