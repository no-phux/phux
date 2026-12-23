//! `ios build`: a `UIKit` host and the real Rune Rust staticlib, without
//! Xcode projects, plus the widget extension for an identity with an App
//! Group.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use clap::Parser;
use plist::Dictionary;
use serde::Serialize;
use serde_json::{Value, json};

use super::run::Checkout;
use super::steps::Build;
use crate::paths;

pub(crate) const MIN_IOS: &str = "26.0";
pub(crate) const BUNDLE_ID: &str = "sh.phux.rune.ios";
/// The app's executable and App Intents module.
pub(super) const MODULE: &str = "PhuxRune";
pub(super) const WIDGETS: &str = "PhuxWidgets";
/// An App ID the App Store app already registered: renaming it would drop
/// the widgets people placed.
pub(super) const WIDGET_SUFFIX: &str = ".agentstatus";
/// What the compiler records constant values for: the App Intents types the
/// metadata processor reads (Xcode passes the same list).
pub(crate) const PROTOCOLS: &str = "AppIntent EntityQuery AppEntity TransientEntity AppEnum \
    AppShortcutProviding AppShortcutsProvider AnyResolverProviding AppIntentsPackage \
    DynamicOptionsProvider IntentValueQuery Resolver";

/// `sim`'s choice of two.
pub(crate) const fn pick<T: Copy>(sim: bool, yes: T, no: T) -> T {
    if sim { yes } else { no }
}

/// Who the app is: the preview's own by default; a distributor (phux-mobile
/// ships this host as its App Store app) passes its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Identity {
    pub bundle_id: String,
    pub display_name: String,
    pub url_schemes: Vec<String>,
    pub version: String,
    pub build_number: String,
    pub app_group: Option<String>,
    pub live_gateway: Option<String>,
    pub associated_domains: Vec<String>,
}

fn numeric(version: &str) -> String {
    version.split('-').next().unwrap_or(version).into()
}

type Check = fn(&str) -> Result<String, String>;

fn checked(value: &str, pattern: &str, what: &str) -> Result<String, String> {
    let pattern = regex::Regex::new(&format!("^(?:{pattern})$")).map_err(|e| e.to_string())?;
    let valid = pattern.is_match(value);
    valid
        .then(|| value.into())
        .ok_or_else(|| format!("not a valid {what}: {value:?}"))
}

const BUNDLE: Check = |v| checked(v, r"[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+", "bundle identifier");
const NAME: Check = |v| checked(v, r"[^\x00-\x1f/]{1,30}", "display name");
const SCHEME: Check = |v| checked(v, r"[a-z][a-z0-9+.-]*", "URL scheme");
const VERSION: Check = |v| checked(v, r"[0-9]+(\.[0-9]+){0,2}(-[0-9A-Za-z.-]+)?", "version");
const BUILD: Check = |v| checked(v, r"[0-9]+(\.[0-9]+){0,2}", "build number");
const GROUP: Check = |v| checked(v, r"group(\.[A-Za-z0-9-]+)+", "App Group");
const URL: &str = r"https://[A-Za-z0-9.-]+(:[0-9]+)?(/[A-Za-z0-9._~-]+)*";
const GATEWAY: Check = |v| checked(v, URL, "https gateway URL");
const APPLINKS: &str = r"applinks:[a-z0-9-]+(\.[a-z0-9-]+)+";
const DOMAIN: Check = |v| checked(v, APPLINKS, "associated domain");

fn absolute(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    let path = path.is_absolute().then(|| paths::resolve(path));
    path.ok_or_else(|| "use an absolute output path".into())
}

/// Build a `UIKit` host and the real Rune Rust staticlib, without Xcode projects.
#[derive(Debug, Parser)]
#[command(name = "cargo xtask ios build")]
pub(crate) struct Args {
    #[arg(long, value_parser = absolute)]
    pub out: PathBuf,
    #[arg(long, value_parser = ["simulator", "device"])]
    pub target: String,
    #[arg(long)]
    pub release: bool,
    #[arg(long, value_parser = BUNDLE, default_value = BUNDLE_ID)]
    pub bundle_id: String,
    #[arg(long, value_parser = NAME, default_value = "Phux")]
    pub display_name: String,
    /// A pairing link scheme; repeat for several.
    #[arg(long, value_parser = SCHEME, default_value = "phux-rune")]
    pub url_scheme: Vec<String>,
    /// The marketing version (default: the Rune crate's).
    #[arg(long, value_parser = VERSION)]
    pub version: Option<String>,
    /// The bundle version (default: the version's numeric part).
    #[arg(long, value_parser = BUILD)]
    pub build_number: Option<String>,
    /// An App Group to sign with; builds the widgets and the Lock Screen card.
    #[arg(long, value_parser = GROUP)]
    pub app_group: Option<String>,
    /// The Live Activity gateway's functions URL; keeps the card current
    /// while the app is closed.
    #[arg(long, value_parser = GATEWAY, requires = "app_group")]
    pub live_gateway: Option<String>,
    /// An associated domain the distributor's profile grants, such as
    /// `applinks:phux.sh`; repeat for several. Signing claims them.
    #[arg(long, value_parser = DOMAIN)]
    pub associated_domain: Vec<String>,
    /// Explicit bridge Cargo features, comma-separated. The shipping graph
    /// already links `opencode-view`; omitted keeps the ordinary native app.
    #[arg(long)]
    pub features: Option<String>,
}

impl Args {
    /// The identity these arguments name; `version` is the default version.
    pub(crate) fn identity(&self, version: &str) -> Identity {
        let version = self.version.clone().unwrap_or_else(|| version.into());
        Identity {
            bundle_id: self.bundle_id.clone(),
            display_name: self.display_name.clone(),
            url_schemes: self.url_scheme.clone(),
            build_number: self
                .build_number
                .clone()
                .unwrap_or_else(|| numeric(&version)),
            version,
            app_group: self.app_group.clone(),
            live_gateway: self.live_gateway.clone(),
            associated_domains: self.associated_domain.clone(),
        }
    }
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let args = Args::parse_from(std::iter::once("ios build".to_owned()).chain(args));
    let (sim, release) = (args.target == "simulator", args.release);
    let identity = args.identity(&cargo_version(&paths::rune())?);
    let mut host = Checkout;
    let mut build = Build::new(&mut host, &args.out, sim, release)?;
    build.features = args.features.unwrap_or_default();
    let app = build.app(&identity);
    println!("{}", app.context("iOS build failed")?.display());
    Ok(0)
}

pub(crate) fn cargo_version(rune: &Path) -> Result<String> {
    let manifest: toml::Table = toml::from_str(&fs::read_to_string(rune.join("Cargo.toml"))?)?;
    let version = manifest
        .get("package")
        .and_then(|p| p.get("version")?.as_str());
    Ok(version
        .context("Cargo.toml names no package version")?
        .to_owned())
}

pub(super) fn to_dict(value: &Value) -> Result<Dictionary> {
    plist::to_value(value)?
        .into_dictionary()
        .context("not a dictionary")
}

/// The app's Info.plist; `icons` are actool's additions.
pub(crate) fn bundle_plist(
    identity: &Identity,
    sim: bool,
    fonts: &[String],
    icons: Dictionary,
) -> Result<Dictionary> {
    let mut info = icons;
    if let Some(group) = &identity.app_group {
        info.insert("PhuxAppGroup".into(), group.clone().into());
        info.insert("NSSupportsLiveActivities".into(), true.into());
    }
    if let Some(gateway) = &identity.live_gateway {
        info.insert("PhuxLiveGateway".into(), gateway.clone().into());
    }
    // What the distributor signs as com.apple.developer.associated-domains;
    // App.swift opens their https://phux.sh/connect links like phux:// ones.
    if !identity.associated_domains.is_empty() {
        let domains = plist::to_value(&identity.associated_domains)?;
        info.insert("PhuxAssociatedDomains".into(), domains);
    }
    let (id, name) = (&identity.bundle_id, &identity.display_name);
    info.extend(to_dict(&json!({
        "CFBundleIdentifier": id, "CFBundleExecutable": MODULE,
        "CFBundleName": name, "CFBundleDisplayName": name, "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": identity.version, "CFBundleVersion": identity.build_number,
        "MinimumOSVersion": MIN_IOS,
        "CFBundleSupportedPlatforms": [pick(sim, "iPhoneSimulator", "iPhoneOS")],
        // A fixed portrait phone form for now; iPad would be a letterboxed lie.
        "LSRequiresIPhoneOS": true, "UIDeviceFamily": [1],
        // Without this an iPhone caps the display link at 60 Hz.
        "CADisableMinimumFrameDurationOnPhone": true,
        "UILaunchScreen": {"UIColorName": "LaunchGround"}, "UIAppFonts": fonts,
        // Only the OS's TLS/QUIC and standard authentication: exempt, so App
        // Store Connect asks no export-compliance question per upload.
        "ITSAppUsesNonExemptEncryption": false,
        "NSCameraUsageDescription":
            "Scan a Phux pairing QR to connect, or take a photo to attach to a terminal.",
        "NSLocalNetworkUsageDescription":
            "Connect securely to your computer and get its Phux pairing code over SSH.",
        // Dictation.swift: the Action Button's "Dictate to Phux".
        "NSMicrophoneUsageDescription": "Hear what you say to send it to a terminal.",
        "NSSpeechRecognitionUsageDescription": "Turn what you say into text to send to a terminal.",
        // App.swift accepts pairing links on exactly these schemes.
        "CFBundleURLTypes": [{"CFBundleURLName": format!("{id}.pairing"),
                              "CFBundleURLSchemes": identity.url_schemes}],
        "UIApplicationSceneManifest": {
            "UIApplicationSupportsMultipleScenes": false,
            "UISceneConfigurations": {"UIWindowSceneSessionRoleApplication": [{
                "UISceneConfigurationName": "Rune",
                "UISceneDelegateClassName": "PhuxRuneSceneDelegate",
            }]},
        },
        "UISupportedInterfaceOrientations": ["UIInterfaceOrientationPortrait"],
    }))?);
    Ok(info)
}

/// The widget extension's Info.plist: inside the app's identifier, at its version.
pub(crate) fn extension_plist(identity: &Identity, sim: bool) -> Result<Dictionary> {
    to_dict(&json!({
        "CFBundleIdentifier": format!("{}{WIDGET_SUFFIX}", identity.bundle_id),
        "CFBundleExecutable": WIDGETS, "CFBundleName": WIDGETS,
        "CFBundleDisplayName": identity.display_name, "CFBundlePackageType": "XPC!",
        "CFBundleInfoDictionaryVersion": "6.0", "CFBundleShortVersionString": identity.version,
        "CFBundleVersion": identity.build_number, "MinimumOSVersion": MIN_IOS,
        "UIDeviceFamily": [1],
        "CFBundleSupportedPlatforms": [pick(sim, "iPhoneSimulator", "iPhoneOS")],
        "PhuxAppGroup": identity.app_group,
        "NSExtension": {"NSExtensionPointIdentifier": "com.apple.widgetkit-extension"},
    }))
}

/// Xcode's *simulated* entitlements, embedded in the Mach-O rather than
/// asserting an unprovisioned team entitlement in the code signature.
pub(crate) fn simulator_entitlements(bundle_id: &str, group: Option<&str>, push: bool) -> Value {
    let application = format!("PHUXSIMDEV.{bundle_id}");
    let mut entitlements = json!({
        "application-identifier": application, "keychain-access-groups": [application],
        "com.apple.developer.team-identifier": "PHUXSIMDEV", "get-task-allow": true,
    });
    if let Some(group) = group {
        entitlements["com.apple.security.application-groups"] = json!([group]);
    }
    if push {
        entitlements["aps-environment"] = json!("development");
    }
    entitlements
}

/// rustc's `native-static-libs` flags, split as words: their order and
/// duplicates matter. Never eval compiler output.
pub(crate) fn native_static_flags(output: &str) -> Result<Vec<String>> {
    let lines: Vec<&str> = output
        .lines()
        .filter_map(|line| Some(line.split_once("native-static-libs:")?.1.trim()))
        .collect();
    let [line] = lines[..] else {
        bail!("expected exactly one rustc native-static-libs record")
    };
    let flags = shlex::split(line).filter(|flags| !flags.is_empty());
    flags.context("rustc returned no native static libraries")
}
