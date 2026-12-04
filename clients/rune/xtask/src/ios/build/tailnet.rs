//! The pinned, isolated `SwiftPM` build of `RuneTailnet` for the direct
//! `UIKit` build: no signing keys or system VPN are touched, and every
//! package, build and cache product lives under `OUT/tailnet`.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Read as _};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use super::app::pick;
use super::run::{Arg, Env, Host, Step, clear, cmd, copy, glob, sha256, walk, write_json};
use crate::paths;

pub(crate) const ARTIFACT_URL: &str = "https://github.com/no-phux/libtailscale/releases/\
    download/tailscalekit-3af8bca979a5/TailscaleKit-3af8bca979a5.xcframework.zip";
pub(crate) const ARTIFACT_SHA256: &str =
    "610fe434360393508d61138da3ba86ca01c4640dc6e95341c1ec1dcf4e07631d";
pub(crate) const TAILSCALE_REVISION: &str = "3af8bca979a5e3f7e93e603fbc71b2c02b2512ad";
pub(crate) const GO_VERSION: &str = "1.27.2";

/// What the app build links, embeds and credits.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Payload {
    pub swift_flags: Vec<String>,
    pub frameworks: Vec<PathBuf>,
    pub resources: Vec<PathBuf>,
    pub notices: String,
}

/// `Tailnet/license-sources.json`: the SDK's Go and Tailscale modules.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Inventory {
    pub artifact_revision: String,
    pub go_version: String,
    #[serde(rename = "inventory_sha256")]
    pub sha256: String,
    pub modules: Vec<Module>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Module {
    pub name: String,
    pub version: String,
    pub license: String,
    pub text_sha256: String,
}

/// A logged step's stdout.
fn run(
    host: &mut impl Host,
    out: &Path,
    env: &Env,
    name: &str,
    command: Vec<String>,
) -> Result<String> {
    host.run(Step {
        name,
        command,
        env,
        out,
        timeout: 2400,
        stdout_only: true,
    })
}

pub(crate) fn verify_archive(archive: &Path, expected: &str) -> Result<()> {
    if sha256(&fs::read(archive)?) != expected {
        bail!("TailscaleKit archive checksum mismatch; refusing to extract or link");
    }
    let package = zip::ZipArchive::new(fs::File::open(archive)?)?;
    for name in package.file_names() {
        let path = PathBuf::from(&*name?);
        if path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            bail!("unsafe TailscaleKit archive path");
        }
    }
    Ok(())
}

/// The checked xcframework, from `RUNE_TAILSCALE_ARCHIVE`, a cache or the
/// network: its checksum is mandatory either way.
pub(crate) fn artifact(host: &mut impl Host, out: &Path, env: &Env) -> Result<PathBuf> {
    let archive = out.join("TailscaleKit.xcframework.zip");
    if !archive.exists() {
        let partial = archive.with_extension("partial");
        match env
            .get("RUNE_TAILSCALE_ARCHIVE")
            .filter(|path| !path.is_empty())
        {
            Some(supplied) => drop(fs::copy(supplied, &partial)?),
            None => fs::write(&partial, host.fetch(ARTIFACT_URL, 1 << 31)?)?,
        }
        verify_archive(&partial, ARTIFACT_SHA256)?;
        fs::rename(&partial, &archive)?;
    }
    // Also validate an existing cache, before trusting it.
    verify_archive(&archive, ARTIFACT_SHA256)?;
    let extracted = out.join("artifact");
    clear(&extracted)?; // Only our disposable, checksum-derived output.
    fs::create_dir(&extracted)?;
    let ditto = cmd("/usr/bin/ditto -x -k {} {}", &[&archive, &extracted]);
    run(host, out, env, "extract", ditto)?;
    let mut found = walk(&extracted)?;
    found.retain(|path| path.ends_with("TailscaleKit.xcframework"));
    let [xcframework] = &found[..] else {
        bail!("expected exactly one TailscaleKit xcframework")
    };
    Ok(xcframework.clone())
}

/// The arm64 iOS framework: the simulator's or the device's.
pub(crate) fn framework_slice(xcframework: &Path, sim: bool) -> Result<PathBuf> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Info {
        available_libraries: Vec<Library>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Library {
        supported_platform: String,
        supported_platform_variant: Option<String>,
        supported_architectures: Vec<String>,
        #[serde(rename = "LibraryIdentifier")]
        identifier: String,
        #[serde(rename = "LibraryPath")]
        path: String,
    }
    let info: Info = plist::from_file(xcframework.join("Info.plist"))?;
    let fits = |item: &&Library| {
        let arm64 = item
            .supported_architectures
            .iter()
            .any(|arch| arch == "arm64");
        let variant = item.supported_platform_variant.as_deref();
        arm64 && item.supported_platform == "ios" && variant == sim.then_some("simulator")
    };
    let matches: Vec<&Library> = info.available_libraries.iter().filter(fits).collect();
    let [item] = matches[..] else {
        bail!("missing or ambiguous arm64 TailscaleKit slice")
    };
    let result = xcframework.join(&item.identifier).join(&item.path);
    if !result.ends_with("TailscaleKit.framework") || !result.is_dir() {
        bail!("missing TailscaleKit framework");
    }
    Ok(result)
}

/// `to` relative to the directory `from`.
fn relative(to: &Path, from: &Path) -> PathBuf {
    let (to, from): (Vec<_>, Vec<_>) = (to.components().collect(), from.components().collect());
    let common = to.iter().zip(&from).take_while(|(a, b)| a == b).count();
    let up = from[common..].iter().map(|_| Component::ParentDir);
    up.chain(to[common..].iter().copied()).collect()
}

/// The package mirrored under `out`, so even manifest caches and
/// Package.resolved rewrites stay there, with a local binary target: the
/// downloaded bytes were checked, and `SwiftPM` must not fetch a second copy.
fn copied_package(package: &Path, out: &Path, xcframework: &Path) -> Result<PathBuf> {
    let destination = out.join("package");
    clear(&destination)?; // Our source mirror, never the worktree.
    copy(
        package,
        &destination,
        &[".build", ".swiftpm", "__pycache__"],
    )?;
    let manifest = fs::read_to_string(package.join("Package.swift"))?;
    let start = manifest
        .find("        .binaryTarget(")
        .context("no binary target")?;
    let end = start
        + manifest[start..]
            .find("        .target(name:")
            .context("no target")?;
    let path = serde_json::to_string(&relative(xcframework, &destination))?;
    let local = format!("        .binaryTarget(name: \"TailscaleKit\", path: {path}),\n");
    let text = [&manifest[..start], &local, &manifest[end..]].concat();
    fs::write(destination.join("Package.swift"), text)?;
    Ok(destination)
}

/// A module's license text from its pinned public upstream.
pub(crate) fn fetched_license(host: &mut impl Host, module: &Module) -> Result<String> {
    let (name, version) = (&module.name, &module.version);
    let raw = match name.as_str() {
        "libtailscale" => format!("no-phux/libtailscale/{TAILSCALE_REVISION}"),
        "go" => format!("golang/go/go{GO_VERSION}"),
        _ => String::new(),
    };
    let url = if raw.is_empty() {
        format!("https://proxy.golang.org/{name}/@v/v{version}.zip")
    } else {
        format!("https://raw.githubusercontent.com/{raw}/LICENSE")
    };
    let data = host.fetch(&url, 100_000_000)?;
    if data.len() > 100_000_000 {
        bail!("license source too large for {name}");
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if !raw.is_empty() {
        return Ok(text(&data));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    for candidate in ["LICENSE", "LICENSE.txt", "LICENSE.md", "COPYING", "LICENCE"] {
        if let Ok(mut file) = archive.by_name(&format!("{name}@v{version}/{candidate}")) {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            return Ok(text(&bytes));
        }
    }
    bail!("no upstream license for {name} {version}")
}

/// The SDK's Go and Tailscale notices: each text is cached under `out` only
/// once its pinned checksum matches, and checked again when reused.
pub(crate) fn tailscale_notices(
    host: &mut impl Host,
    package: &Path,
    out: &Path,
) -> Result<String> {
    let inventory = fs::read_to_string(package.join("license-sources.json"))?;
    let inventory: Inventory = serde_json::from_str(&inventory)?;
    let pinned = (
        inventory.artifact_revision.as_str(),
        inventory.go_version.as_str(),
    );
    if pinned != (TAILSCALE_REVISION, GO_VERSION) {
        bail!("TailscaleKit license inventory version mismatch");
    }
    let modules = &inventory.modules;
    let version = |name| {
        Some(
            modules
                .iter()
                .rev()
                .find(|m| m.name == name)?
                .version
                .as_str(),
        )
    };
    let expected = (Some(&TAILSCALE_REVISION[..12]), Some(GO_VERSION));
    if (version("libtailscale"), version("go")) != expected {
        bail!("TailscaleKit license module version mismatch");
    }
    let cache = out.join("licenses");
    fs::create_dir_all(&cache)?;
    let mut parts = String::new();
    for module in modules {
        let path = cache.join(format!("{}.txt", module.text_sha256));
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => fetched_license(host, module)?,
        };
        if sha256(text.as_bytes()) != module.text_sha256 {
            bail!("license checksum mismatch for {}", module.name);
        }
        fs::write(&path, &text)?;
        let Module {
            name,
            version,
            license,
            ..
        } = module;
        write!(parts, "\n{name} {version} ({license})\n{text}\n")?;
    }
    Ok(parts)
}

/// Every pinned Swift package's license and notice files, then `tailscale`.
pub(crate) fn notices(package: &Path, checkouts: &Path, tailscale: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Resolved {
        pins: Vec<Pin>,
    }
    #[derive(Deserialize)]
    struct Pin {
        identity: String,
        state: State,
    }
    #[derive(Deserialize)]
    struct State {
        version: String,
        revision: String,
    }
    let resolved = fs::read_to_string(package.join("Package.resolved"))?;
    let resolved: Resolved = serde_json::from_str(&resolved)?;
    let legal = |name: &str| {
        ["LICENSE", "NOTICE"]
            .iter()
            .any(|p| name.to_uppercase().starts_with(p))
    };
    let mut parts = String::from("RuneTailnet third-party notices\n");
    for Pin { identity, state } in resolved.pins {
        let mut files = glob(&checkouts.join(&identity), legal);
        files.retain(|path| path.is_file());
        if files.is_empty() {
            bail!("missing license notices for pinned package {identity}");
        }
        write!(
            parts,
            "\n{identity} {} ({})\n",
            state.version, state.revision
        )?;
        for file in files {
            let name = file.file_name().unwrap_or_default().arg();
            write!(parts, "\n{name}\n{}\n", fs::read_to_string(&file)?)?;
        }
    }
    Ok(parts + tailscale)
}

/// Swift modules serialize their C imports. A direct swiftc app build is
/// outside `SwiftPM`, so supply the same generated C maps and shim maps.
fn clang_module_flags(out: &Path, sdk: &str) -> Result<Vec<String>> {
    let generated = format!("build/out/Intermediates.noindex/GeneratedModuleMaps-{sdk}");
    let mut maps = glob(&out.join(generated), |n| {
        n.starts_with("CNIO") && n.ends_with(".modulemap")
    });
    let checkouts = out.join("build/checkouts");
    let shims = [
        "swift-atomics/Sources/_AtomicsShims",
        "swift-nio/Sources/CNIOWindows",
    ];
    maps.extend(shims.map(|dir| checkouts.join(dir).join("include/module.modulemap")));
    if !maps.iter().all(|map| map.is_file()) {
        bail!("missing SwiftPM C shim module maps");
    }
    let flag = |map: &PathBuf| {
        [
            "-Xcc".into(),
            format!("-fmodule-map-file={}", map.display()),
        ]
    };
    Ok(maps.iter().flat_map(flag).collect())
}

/// The build's environment without PHUX_* or SDKROOT, caching under `out`.
pub(crate) fn isolated(env: &Env, out: &Path) -> Env {
    // SwiftPM executes package manifests on macOS even for an iOS product.
    // An inherited iOS SDKROOT makes those host manifests uncompilable. The
    // target SDK belongs in SwiftPM's --sdk option, not its host environment.
    let mut env = env.clone();
    env.retain(|key, _| !key.starts_with("PHUX_") && key != "SDKROOT");
    env.insert(
        "CLANG_MODULE_CACHE_PATH".into(),
        out.join("clang-cache").arg(),
    );
    env.insert(
        "SWIFTPM_MODULECACHE_OVERRIDE".into(),
        out.join("swift-cache").arg(),
    );
    env
}

/// Swift flags, dynamic frameworks, resource bundles and notices for the
/// app. `RUNE_TAILSCALE_ARCHIVE` optionally supplies an offline archive.
pub(crate) fn prepare(
    host: &mut impl Host,
    out: &Path,
    env: &Env,
    sim: bool,
    release: bool,
) -> Result<Payload> {
    let out = paths::resolve(out).join("tailnet");
    fs::create_dir_all(&out)?;
    let env = isolated(env, &out);
    let xcframework = artifact(host, &out, &env)?;
    let framework = framework_slice(&xcframework, sim)?;
    let notices = tailscale_notices(host, &host.layout().ios.join("Tailnet"), &out)?;
    swift_build(
        host,
        &out,
        &env,
        [&xcframework, &framework],
        &notices,
        (sim, release),
    )
}

/// Build the `RuneTailnet` product with `SwiftPM`, isolated under `out`,
/// against the checked `[xcframework, framework]`.
pub(crate) fn swift_build(
    host: &mut impl Host,
    out: &Path,
    env: &Env,
    [xcframework, framework]: [&Path; 2],
    tailscale: &str,
    (sim, release): (bool, bool),
) -> Result<Payload> {
    let source = host.layout().ios.join("Tailnet");
    let package = copied_package(&source, out, xcframework)?;
    let sdk = pick(sim, "iphonesimulator", "iphoneos");
    let show = cmd("/usr/bin/xcrun --sdk {} --show-sdk-path", &[&sdk]);
    let sdk_path = run(host, out, env, "sdk", show)?.trim().to_owned();
    let line = "/usr/bin/xcrun --sdk macosx swift build --package-path {} --scratch-path {} \
        --cache-path {} --config-path {} --security-path {} --manifest-cache local \
        --disable-keychain --disable-netrc --force-resolved-versions --sdk {} --triple {} \
        --configuration {} --build-system swiftbuild --jobs 8";
    let [scratch, cache, config, security] =
        ["build", "cache", "config", "security"].map(|d| out.join(d));
    let triple = format!("arm64-apple-ios26.0{}", pick(sim, "-simulator", ""));
    let profile = pick(release, "release", "debug");
    let args: [&dyn Arg; 8] = [
        &package, &scratch, &cache, &config, &security, &sdk_path, &triple, &profile,
    ];
    let swift = cmd(line, &args);
    run(
        host,
        out,
        env,
        "build",
        [swift.clone(), cmd("--product RuneTailnet", &[])].concat(),
    )?;
    let listing = [swift, cmd("--show-bin-path", &[])].concat();
    let products = PathBuf::from(run(host, out, env, "products", listing)?.trim());
    let library = products.join("libRuneTailnet.a");
    let modules = Some(products.join("Modules"))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| products.clone());
    if !library.is_file() || !modules.join("RuneTailnet.swiftmodule").exists() {
        bail!("SwiftPM did not produce the RuneTailnet static library and module");
    }
    let line = "-I {} -F {} {} -framework TailscaleKit -Xlinker -rpath -Xlinker \
        @executable_path/Frameworks";
    let parent = framework.parent().context("framework has no parent")?;
    let mut swift_flags = cmd(line, &[&modules, &parent, &library]);
    swift_flags.extend(clang_module_flags(out, sdk)?);
    // Static-package privacy resources live outside the .a. Preserve each
    // bundle's original name so Bundle.module can find it in the app root.
    let mut resources = glob(&products, |name| name.ends_with(".bundle"));
    resources.push(package.join("PrivacyInfo.xcprivacy"));
    let notices = notices(&source, &out.join("build/checkouts"), tailscale)?;
    let frameworks = vec![framework.to_path_buf()];
    let payload = Payload {
        swift_flags,
        frameworks,
        resources,
        notices,
    };
    write_json(&out.join("integration.json"), &payload)?;
    Ok(payload)
}
