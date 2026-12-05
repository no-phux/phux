//! The `ios build` steps: Rust, Swift, App Intents, resources, assets,
//! the tailnet SDK and the widget extension.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use plist::Dictionary;
use serde_json::json;

use super::app::{
    Identity, MIN_IOS, MODULE, PROTOCOLS, WIDGET_SUFFIX, WIDGETS, bundle_plist, extension_plist,
    native_static_flags, pick, simulator_entitlements, to_dict,
};
use super::run::{Arg, Env, Host, Layout, Step, clear, cmd, copy, copy_into, glob, write_json};
use super::tailnet::Payload;
use crate::paths;

/// The directory clippy already uses, so rust-cache can keep
/// libghostty-vt-sys: a caller's `CARGO_TARGET_DIR`, or the Rune workspace
/// target. CI must not set it: rust-cache hashes the job environment.
fn cargo_target_dir(env: &Env, rune: &Path) -> PathBuf {
    let configured = env.get("CARGO_TARGET_DIR").filter(|dir| !dir.is_empty());
    configured.map_or_else(|| rune.join("target"), PathBuf::from)
}

/// The Swift sources of `dir` and Shared/, sorted, as arguments.
fn swift_sources(ios: &Path, dir: &str) -> Vec<String> {
    let swift = |name: &str| has_extension(name, "swift");
    let mut sources = glob(&ios.join(dir), swift);
    sources.extend(glob(&ios.join("Shared"), swift));
    sources.sort();
    sources.iter().map(Arg::arg).collect()
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name).extension().is_some_and(|e| e == extension)
}

/// `-Xlinker FLAG` for each flag.
fn xlinker(flags: &[String]) -> Vec<String> {
    flags
        .iter()
        .flat_map(|flag| ["-Xlinker".into(), flag.clone()])
        .collect()
}

/// One build: its host, output directory, environment and target.
#[derive(Debug)]
pub(crate) struct Build<'a, H> {
    pub host: &'a mut H,
    pub out: &'a Path,
    pub env: Env,
    pub sim: bool,
    pub release: bool,
    pub layout: Layout,
}

impl<'a, H: Host> Build<'a, H> {
    /// A build into `out`, in the Apple toolchain's environment.
    pub(crate) fn new(host: &'a mut H, out: &'a Path, sim: bool, release: bool) -> Result<Self> {
        let layout = host.layout();
        let mut env = host.apple_environment()?;
        env.insert("IPHONEOS_DEPLOYMENT_TARGET".into(), MIN_IOS.into());
        let target_dir = cargo_target_dir(&env, &layout.rune).arg();
        env.insert("CARGO_TARGET_DIR".into(), target_dir);
        Ok(Self {
            host,
            out,
            env,
            sim,
            release,
            layout,
        })
    }

    fn run(
        &mut self,
        name: &str,
        timeout: u64,
        command: Vec<String>,
        stdout_only: bool,
    ) -> Result<String> {
        let (env, out) = (&self.env, self.out);
        self.host.run(Step {
            name,
            command,
            env,
            out,
            timeout,
            stdout_only,
        })
    }

    fn step(&mut self, name: &str, timeout: u64, command: Vec<String>) -> Result<String> {
        self.run(name, timeout, command, false)
    }

    /// A tool's stdout.
    fn read(&mut self, name: &str, line: &str, args: &[&dyn Arg]) -> Result<String> {
        self.run(name, 300, cmd(line, args), true)
    }

    fn sign(&mut self, name: &str, path: &Path) -> Result<String> {
        let line = "/usr/bin/codesign --force --sign - --timestamp=none {}";
        self.step(name, 120, cmd(line, &[&path]))
    }

    /// `out/NAME.plist`, holding `value`.
    fn plist(&self, name: &str, value: &serde_json::Value) -> Result<PathBuf> {
        let path = self.out.join(format!("{name}.plist"));
        plist::to_file_xml(&path, &to_dict(value)?)?;
        Ok(path)
    }

    const fn sdk(&self) -> &'static str {
        pick(self.sim, "iphonesimulator", "iphoneos")
    }

    fn swift_target(&self) -> String {
        let variant = pick(self.sim, "-simulator", "");
        format!("arm64-apple-ios{MIN_IOS}{variant}")
    }

    /// Build the app into `out`/Phux Rune.app.
    pub(crate) fn app(&mut self, identity: &Identity) -> Result<PathBuf> {
        let sources = swift_sources(&self.layout.ios, "Sources");
        if sources.is_empty() || !self.layout.ios.join("Bridge.h").is_file() {
            bail!("the native Swift sources and Bridge.h must exist before building");
        }
        fs::create_dir_all(self.out)?;
        let app = self.out.join("Phux Rune.app");
        // Never overwrite a prior build or somebody else's bundle.
        fs::create_dir(&app).context(app.display().to_string())?;
        let triple = pick(self.sim, "aarch64-apple-ios-sim", "aarch64-apple-ios");
        let (library, flags, profile) = self.rust(triple)?;
        let tailnet = self
            .host
            .tailnet(self.out, &self.env, self.sim, self.release)?;
        let ld_flags = [xlinker(&flags), tailnet.swift_flags.clone()].concat();
        self.swift(&app, &sources, &library, ld_flags, identity)?;
        let fonts = self.copy_resources(&app, triple)?;
        self.embed_tailnet(&app, &tailnet)?;
        let icons = self.compile_assets(&app)?;
        let info = bundle_plist(identity, self.sim, &fonts, icons)?;
        plist::to_file_xml(app.join("Info.plist"), &info)?;
        if identity.app_group.is_some() {
            self.widgets(&app, identity)?;
        }
        // A device build is an unsigned development bundle, not an installable IPA.
        if self.sim {
            self.sign("sign", &app)?;
            let verify = cmd("/usr/bin/codesign --verify --strict --deep {}", &[&app]);
            self.step("verify-sign", 120, verify)?;
        }
        let revision = self
            .read("revision", "git rev-parse HEAD", &[])?
            .trim()
            .to_owned();
        write_json(
            &self.out.join("build.json"),
            &json!({
                "schema": 1, "app": app, "target": triple, "minimum_ios": MIN_IOS,
                "profile": profile, "revision": revision, "native_static_flags": flags,
                "signed": self.sim, "identity": identity,
            }),
        )?;
        Ok(app)
    }

    /// The staticlib, the native libraries it needs, and its profile.
    pub(crate) fn rust(&mut self, triple: &str) -> Result<(PathBuf, Vec<String>, &'static str)> {
        let profile = pick(self.release, "release", "debug");
        let produced = cargo_target_dir(&self.env, &self.layout.rune)
            .join(triple)
            .join(profile);
        let produced = produced.join("libphux_rune_ios.a");
        // A restored archive must not satisfy is_file() without this cargo run.
        if produced.exists() {
            fs::remove_file(&produced)?;
        }
        let line = "cargo rustc --manifest-path {} -p phux-rune-ios --lib --locked \
            --target {} {} -- --print native-static-libs";
        let manifest = self.layout.rune.join("Cargo.toml");
        let release = pick(self.release, "--release", "");
        let output = self.step("rust", 2400, cmd(line, &[&manifest, &triple, &release]))?;
        let flags = native_static_flags(&output)?;
        if !produced.is_file() {
            bail!("cargo did not produce {}", produced.display());
        }
        let library = self.out.join("cargo").join(triple).join(profile);
        fs::create_dir_all(&library)?;
        let library = library.join("libphux_rune_ios.a");
        if paths::resolve(&produced) != paths::resolve(&library) {
            fs::copy(&produced, &library)?;
        }
        Ok((library, flags, profile))
    }

    /// swiftc's shared head: language mode, target, SDK, module cache and
    /// optimization; and the SDK's path.
    fn swiftc(&mut self, sdk_step: &str) -> Result<(Vec<String>, String)> {
        let sdk = self.read(
            sdk_step,
            "/usr/bin/xcrun --sdk {} --show-sdk-path",
            &[&self.sdk()],
        );
        let sdk = sdk?.trim().to_owned();
        let cache = self.out.join("module-cache");
        fs::create_dir_all(&cache)?;
        let line = "/usr/bin/xcrun --sdk {} swiftc -swift-version 6 \
            -strict-concurrency=complete -warnings-as-errors -target {} -sdk {} \
            -module-cache-path {} {}";
        let (target, optimize) = (self.swift_target(), pick(self.release, "-O", "-Onone"));
        Ok((
            cmd(line, &[&self.sdk(), &target, &sdk, &cache, &optimize]),
            sdk,
        ))
    }

    /// The app executable, linked with `ld_flags` (linker and Swift flags), and
    /// its App Intents constant values and metadata.
    pub(crate) fn swift(
        &mut self,
        app: &Path,
        sources: &[String],
        library: &Path,
        mut ld_flags: Vec<String>,
        identity: &Identity,
    ) -> Result<()> {
        if self.sim {
            let (id, group) = (&identity.bundle_id, identity.app_group.as_deref());
            let push = identity.live_gateway.is_some();
            let path = self.plist(
                "simulator-entitlements",
                &simulator_entitlements(id, group, push),
            )?;
            ld_flags.extend(xlinker(&cmd(
                "-sectcreate __TEXT __entitlements {}",
                &[&path],
            )));
        }
        let consts = self.out.join(format!("{MODULE}.swiftconstvalues"));
        let protocols = self.out.join("app-intents-protocols.json");
        write_json(
            &protocols,
            &PROTOCOLS.split_whitespace().collect::<Vec<_>>(),
        )?;
        let (head, sdk) = self.swiftc("sdk")?;
        let line = "-module-name {} -wmo -emit-const-values-path {} -Xfrontend \
            -const-gather-protocols-file -Xfrontend {} -import-objc-header {} \
            -parse-as-library";
        let bridge = self.layout.ios.join("Bridge.h");
        let intents = cmd(line, &[&MODULE, &consts, &protocols, &bridge]);
        let (library, output) = (vec![library.arg()], cmd("-o {}", &[&app.join(MODULE)]));
        let command = [head, intents, sources.to_vec(), library, ld_flags, output].concat();
        self.step("swift", 600, command)?;
        self.intents(app, sources, &sdk, &consts)
    }

    /// The App Intents metadata (Metadata.appintents), as Xcode writes it:
    /// without it the system never sees the app's shortcuts, so the Action
    /// Button can't offer Dictate (Sources/Dictation.swift).
    fn intents(&mut self, app: &Path, sources: &[String], sdk: &str, consts: &Path) -> Result<()> {
        let sources_list = self.out.join("app-intents-sources.txt");
        fs::write(
            &sources_list,
            sources.iter().map(|s| s.clone() + "\n").collect::<String>(),
        )?;
        let consts_list = self.out.join("app-intents-consts.txt");
        fs::write(&consts_list, consts.arg() + "\n")?;
        let swiftc = self.read("find-swiftc", "/usr/bin/xcrun --find swiftc", &[])?;
        let toolchain = Path::new(swiftc.trim())
            .ancestors()
            .nth(3)
            .context("unknown swiftc")?;
        let xcode = self.read("xcode-version", "/usr/bin/xcodebuild -version", &[])?;
        let version = xcode
            .split_whitespace()
            .last()
            .context("no Xcode version")?;
        let line = "/usr/bin/xcrun appintentsmetadataprocessor --output {} --toolchain-dir {} \
            --module-name {} --sdk-root {} --xcode-version {} --platform-family iOS \
            --deployment-target {} --target-triple {} --binary-file {} --source-file-list {} \
            --swift-const-vals-list {} --force";
        let (target, binary) = (self.swift_target(), app.join(MODULE));
        let args: [&dyn Arg; 10] = [
            &app,
            &toolchain,
            &MODULE,
            &sdk,
            &version,
            &MIN_IOS,
            &target,
            &binary,
            &sources_list,
            &consts_list,
        ];
        self.step("app-intents", 300, cmd(line, &args))?;
        if !app
            .join("Metadata.appintents/extract.actionsdata")
            .is_file()
        {
            bail!("the App Intents metadata was not written");
        }
        Ok(())
    }

    /// Licenses, fonts and the bridge's third-party notices; the font names.
    pub(crate) fn copy_resources(&mut self, app: &Path, triple: &str) -> Result<Vec<String>> {
        let (repo, rune) = (&self.layout.repo, &self.layout.rune);
        let fonts = glob(&rune.join("assets/fonts"), |name| {
            has_extension(name, "ttf")
        });
        if fonts.is_empty() {
            bail!("no bundled fonts");
        }
        let licenses = glob(&rune.join("assets/fonts"), |name| {
            name.ends_with("-OFL.txt")
        });
        for source in [repo.join("LICENSE"), repo.join("NOTICE")]
            .iter()
            .chain(&fonts)
            .chain(&licenses)
        {
            copy_into(source, app)?;
        }
        // Resolve from the bridge manifest: the desktop root graph can omit
        // native bridge-only dependencies. Reuse the packaging notice renderer.
        let script = |name: &str| serde_json::to_string(&rune.join("scripts").join(name));
        let (renderer, reader) = (script("third-party.ts")?, script("notice-texts.ts")?);
        let line =
            "cargo metadata --locked --format-version 1 --filter-platform {} --manifest-path {}";
        let bridge = self.layout.ios.join("bridge/Cargo.toml");
        let metadata = self.read("notice-metadata", line, &[&triple, &bridge])?;
        let path = self.out.join("notice-metadata.json");
        fs::write(&path, metadata)?;
        let script = format!(
            "
import {{ canonicalLicenses, renderNotices, shippedCrates }} from {renderer};
import {{ identityNotices, runeNoticeReader }} from {reader};
const crates = shippedCrates(await Bun.file(process.argv[1]).text());
if (!crates.some(c => c.name === 'phux-rune-ios')) throw new Error('missing bridge notices');
const read = runeNoticeReader(crates, canonicalLicenses());
process.stdout.write(renderNotices(crates, read, 'Phux Rune') + identityNotices());
"
        );
        let notices = self.read("third-party-notices", "bun -e {} {}", &[&script, &path])?;
        if notices.trim().is_empty() {
            bail!("empty third-party notices");
        }
        fs::write(app.join("THIRD-PARTY-NOTICES.txt"), notices)?;
        Ok(fonts
            .iter()
            .filter_map(|font| Some(font.file_name()?.arg()))
            .collect())
    }

    /// The home-screen icon, a launch colour matching the terminal so a
    /// light-mode phone does not flash white before the first frame, and the
    /// house accent (with its dark and increased-contrast appearances) that
    /// `UIKit` tints with. Returns actool's Info.plist additions.
    pub(crate) fn compile_assets(&mut self, app: &Path) -> Result<Dictionary> {
        let catalog = self.out.join("Assets.xcassets");
        clear(&catalog)?; // Our derived catalog, never a source tree.
        let info = json!({"author": "xcode", "version": 1});
        let (icon, ground) = (
            catalog.join("AppIcon.appiconset"),
            catalog.join("LaunchGround.colorset"),
        );
        fs::create_dir_all(&icon)?;
        fs::create_dir_all(&ground)?;
        write_json(&catalog.join("Contents.json"), &json!({"info": info}))?;
        copy_into(&self.layout.ios.join("AppIcon.png"), &icon)?;
        write_json(
            &icon.join("Contents.json"),
            &json!({"info": info, "images": [{
                "filename": "AppIcon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024",
            }]}),
        )?;
        // The app icon's own ground (#090A0C), also the root view's before a frame.
        write_json(
            &ground.join("Contents.json"),
            &json!({"info": info, "colors": [{
                "idiom": "universal", "color": {"color-space": "srgb", "components":
                    {"red": "0x09", "green": "0x0A", "blue": "0x0C", "alpha": "1.000"}},
            }]}),
        )?;
        // Generated by `just design-gen`; never edited here.
        copy_into(
            &self.layout.ios.join("Assets/AccentColor.colorset"),
            &catalog,
        )?;
        let partial = self.out.join("assets-info.plist");
        let line = "/usr/bin/xcrun actool {} --compile {} --platform {} \
            --minimum-deployment-target {} --target-device iphone --app-icon AppIcon \
            --accent-color AccentColor --output-partial-info-plist {} --errors --warnings";
        let args: [&dyn Arg; 5] = [&catalog, &app, &self.sdk(), &MIN_IOS, &partial];
        self.step("assets", 300, cmd(line, &args))?;
        let icons: Dictionary = plist::from_file(&partial)?;
        if !icons.contains_key("CFBundleIcons") || !app.join("Assets.car").is_file() {
            bail!("actool did not compile the app icon");
        }
        Ok(icons)
    }

    /// Frameworks (each signed inside-out on the simulator), resources at
    /// the app root, and the SDK's notices after the bridge's.
    pub(crate) fn embed_tailnet(&mut self, app: &Path, tailnet: &Payload) -> Result<()> {
        for framework in &tailnet.frameworks {
            copy_into(framework, &app.join("Frameworks"))?;
            let name = framework.file_name().unwrap_or_default();
            let stem = framework.file_stem().unwrap_or_default().arg();
            if self.sim {
                self.sign(&format!("sign-{stem}"), &app.join("Frameworks").join(name))?;
            }
        }
        for resource in &tailnet.resources {
            copy_into(resource, app)?;
        }
        let notices = app.join("THIRD-PARTY-NOTICES.txt");
        let mut notices = fs::OpenOptions::new().append(true).open(notices)?;
        Ok(write!(notices, "\n{}", tailnet.notices)?)
    }

    /// The widget extension: the Lock Screen card, the Dynamic Island and the
    /// agents widget (Widgets/, Shared/), signed with the app's App Group.
    fn widgets(&mut self, app: &Path, identity: &Identity) -> Result<()> {
        let appex = app.join("PlugIns").join(format!("{WIDGETS}.appex"));
        fs::create_dir_all(&appex)?;
        let mut ld_flags = cmd("-e _NSExtensionMain", &[]);
        if self.sim {
            let id = format!("{}{WIDGET_SUFFIX}", identity.bundle_id);
            let entitlements = simulator_entitlements(&id, identity.app_group.as_deref(), false);
            let path = self.plist("widget-entitlements", &entitlements)?;
            ld_flags.extend(cmd("-sectcreate __TEXT __entitlements {}", &[&path]));
        }
        let (head, _) = self.swiftc("widget-sdk")?;
        let module = cmd(
            "-module-name {} -application-extension -parse-as-library",
            &[&WIDGETS],
        );
        let sources = swift_sources(&self.layout.ios, "Widgets/Sources");
        let output = cmd("-o {}", &[&appex.join(WIDGETS)]);
        self.step(
            "widget-swift",
            600,
            [head, module, sources, xlinker(&ld_flags), output].concat(),
        )?;
        let catalog = self.out.join("Widgets.xcassets");
        clear(&catalog)?; // Our derived catalog, never a source tree.
        // Generated by `just design-gen`; never edited here.
        copy(&self.layout.ios.join("Widgets/Assets"), &catalog, &[])?;
        let info = json!({"info": {"author": "xcode", "version": 1}});
        write_json(&catalog.join("Contents.json"), &info)?;
        let line = "/usr/bin/xcrun actool {} --compile {} --platform {} \
            --minimum-deployment-target {} --target-device iphone --errors --warnings";
        let args: [&dyn Arg; 4] = [&catalog, &appex, &self.sdk(), &MIN_IOS];
        self.step("widget-assets", 300, cmd(line, &args))?;
        plist::to_file_xml(
            appex.join("Info.plist"),
            &extension_plist(identity, self.sim)?,
        )?;
        if self.sim {
            self.sign("sign-widgets", &appex)?;
        }
        Ok(())
    }
}
