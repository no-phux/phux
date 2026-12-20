//! `ios package-ota`: sign a device bundle with an existing ad-hoc profile
//! and write a private over-the-air install site.
//!
//! Never creates certificates, exports private keys, registers devices or
//! installs apps. The caller hosts only OUT/site over HTTPS, never OUT.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, anyhow, bail};
use clap::Parser;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use plist::{Dictionary, Value};
use serde_json::json;
use sha1::{Digest as _, Sha1};
use zip::write::SimpleFileOptions;

use super::run::{self, Arg, cmd, copy, glob, hex, walk};
use crate::paths;

pub(crate) const BUNDLE_ID: &str = "sh.phux.rune.ios";

/// Runs a tool and returns its stdout; a failure carries its stderr.
pub(crate) type Tool<'a> = dyn FnMut(&[String]) -> Result<Vec<u8>> + 'a;

/// Sign a device bundle with an existing ad-hoc profile and write a private OTA site.
#[derive(Debug, Clone, Parser)]
#[command(name = "cargo xtask ios package-ota")]
pub(crate) struct Args {
    #[arg(long)]
    pub app: PathBuf,
    #[arg(long)]
    pub profile: PathBuf,
    /// SHA-1 of a local Apple Distribution identity.
    #[arg(long)]
    pub identity: String,
    /// An existing keychain for profile decoding and signing; does not change defaults.
    #[arg(long)]
    pub keychain: Option<PathBuf>,
    /// Required device coverage; repeat to authorize multiple phones.
    #[arg(long = "device-udid", required = true)]
    pub devices: Vec<String>,
    #[arg(long)]
    pub base_url: String,
    #[arg(long)]
    pub out: PathBuf,
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let args = Args::parse_from(std::iter::once("ios package-ota".to_owned()).chain(args));
    let (app, profile) = (paths::resolve(&args.app), paths::resolve(&args.profile));
    let args = Args {
        app,
        profile,
        out: paths::resolve(&args.out),
        ..args
    };
    let site = package(&mut |argv| run::capture(argv, None, 120), &args)?;
    println!("{}", site.display());
    Ok(0)
}

/// Everything but unreserved characters, escaped (a URL query component).
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) fn quote(value: &str) -> String {
    utf8_percent_encode(value, COMPONENT).to_string()
}

pub(crate) fn escape(text: &str) -> String {
    let entities = [
        ('&', "&amp;"),
        ('<', "&lt;"),
        ('>', "&gt;"),
        ('"', "&quot;"),
        ('\'', "&#x27;"),
    ];
    entities.iter().fold(text.to_owned(), |text, (c, entity)| {
        text.replace(*c, entity)
    })
}

/// The link Safari hands to the iOS installer for `manifest`.
pub(crate) fn install_link(manifest: &str) -> String {
    format!(
        "itms-services://?action=download-manifest&url={}",
        quote(manifest)
    )
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn valid_hostname(host: &str) -> bool {
    if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return host.parse::<std::net::Ipv4Addr>().is_ok();
    }
    let trimmed = host.strip_suffix('.').unwrap_or(host);
    !trimmed.is_empty()
        && trimmed.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn valid_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((inside, tail)) = bracketed.split_once(']') else {
            return false;
        };
        let port_ok = tail.is_empty() || tail.strip_prefix(':').is_some_and(valid_port);
        return inside.parse::<std::net::Ipv6Addr>().is_ok() && port_ok;
    }
    if authority.contains(['[', ']']) {
        return false;
    }
    match authority.split_once(':') {
        Some((host, port)) => valid_hostname(host) && valid_port(port),
        None => valid_hostname(authority),
    }
}

/// An HTTPS directory URL without credentials, query or fragment, ending in `/`.
pub(crate) fn checked_base_url(value: &str) -> Result<String> {
    let refusal =
        || anyhow!("base URL must be an HTTPS directory without credentials/query/fragment");
    let https = value
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    let rest = value.get(8..).filter(|_| https).ok_or_else(refusal)?;
    let valid_chars = rest
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'?' | b'#' | b'\\'));
    let authority = rest.split('/').next().unwrap_or_default();
    if !valid_chars || !valid_authority(authority) {
        return Err(refusal());
    }
    Ok(format!("{}/", value.trim_end_matches('/')))
}

pub(crate) fn text<'a>(dict: &'a Dictionary, key: &str) -> Option<&'a str> {
    dict.get(key).and_then(Value::as_string)
}

/// A list of strings; `None` if it is missing or holds anything else.
pub(crate) fn strings<'a>(dict: &'a Dictionary, key: &str) -> Option<Vec<&'a str>> {
    dict.get(key)?
        .as_array()?
        .iter()
        .map(Value::as_string)
        .collect()
}

/// The profile's entitlements, if it is an unexpired ad-hoc profile for
/// exactly this bundle that names its devices and authorizes `identity`.
pub(crate) fn authorized_entitlements(
    profile: &Dictionary,
    identity: &str,
    now: SystemTime,
) -> Result<Dictionary> {
    let expires = profile.get("ExpirationDate").and_then(Value::as_date);
    if SystemTime::from(expires.context("profile has no expiration")?) <= now {
        bail!("provisioning profile expired");
    }
    let entitlements = profile.get("Entitlements").and_then(Value::as_dictionary);
    let entitlements = entitlements.context("profile has no entitlements")?;
    let application = text(entitlements, "application-identifier");
    let teams = strings(profile, "TeamIdentifier").unwrap_or_default();
    let exact = |team: &str| application == Some(&format!("{team}.{BUNDLE_ID}"));
    if !matches!(teams[..], [team] if exact(team)) {
        bail!("profile does not authorize this exact Rune bundle");
    }
    let set = |dict: &Dictionary, key| dict.get(key).and_then(Value::as_boolean) == Some(true);
    if set(entitlements, "get-task-allow") || set(profile, "ProvisionsAllDevices") {
        bail!("requires ad-hoc distribution, not development or enterprise signing");
    }
    if strings(profile, "ProvisionedDevices")
        .unwrap_or_default()
        .is_empty()
    {
        bail!("ad-hoc profile must name its permitted devices");
    }
    let certificates = profile
        .get("DeveloperCertificates")
        .and_then(Value::as_array);
    let mut prints = certificates
        .into_iter()
        .flatten()
        .filter_map(Value::as_data);
    if !prints.any(|cert| hex(&Sha1::digest(cert)).eq_ignore_ascii_case(identity)) {
        bail!("signing identity is not authorized by this profile");
    }
    Ok(entitlements.clone())
}

pub(crate) fn require_devices(profile: &Dictionary, devices: &[String]) -> Result<()> {
    let normal = |device: &str| device.replace('-', "").to_uppercase();
    let allowed: Vec<String> = strings(profile, "ProvisionedDevices")
        .unwrap_or_default()
        .into_iter()
        .map(normal)
        .collect();
    if devices.is_empty()
        || !devices
            .iter()
            .all(|device| allowed.contains(&normal(device)))
    {
        bail!("provisioning profile does not cover every requested device");
    }
    Ok(())
}

/// The install manifest and its Safari page.
pub(crate) fn site_documents(base_url: &str, version: &str) -> Result<(Value, String)> {
    let base = checked_base_url(base_url)?;
    let manifest = plist::to_value(&json!({"items": [{
        "assets": [{"kind": "software-package", "url": format!("{base}PhuxRune.ipa")}],
        "metadata": {"bundle-identifier": BUNDLE_ID, "bundle-version": version,
                     "kind": "software", "title": "Phux Rune"},
    }]}))?;
    let install = escape(&install_link(&format!("{base}manifest.plist")));
    let version = escape(version);
    let page = format!(
        "<!doctype html><meta charset=utf-8>
<meta name=viewport content='width=device-width,initial-scale=1'><title>Install Phux Rune</title>
<main style='font:20px system-ui;max-width:36em;margin:3em auto;padding:1em'>
<h1>Phux Rune for iPhone</h1><p>Native preview. Open this page in Safari.</p>
<p><a href='{install}'>Install Phux Rune {version}</a></p>
<p>Apple allows installation only on devices registered in this build’s provisioning profile.
This is not TestFlight. Installation and any Developer Mode prompts require your approval.</p>
</main>
"
    );
    Ok((manifest, page))
}

/// The device bundle's Info.plist, if it is the Rune app's.
pub(crate) fn bundle_identity(app: &Path) -> Result<Dictionary> {
    let info: Dictionary = plist::from_file(app.join("Info.plist"))?;
    let required = [
        "CFBundleIdentifier",
        "CFBundleExecutable",
        "CFBundleVersion",
    ];
    if !required.iter().all(|key| info.contains_key(key)) {
        bail!("device bundle is missing required identity/executable/version metadata");
    }
    let platforms = strings(&info, "CFBundleSupportedPlatforms");
    if text(&info, "CFBundleIdentifier") != Some(BUNDLE_ID) || platforms != Some(vec!["iPhoneOS"]) {
        bail!("input must be the Rune device bundle, not a simulator app");
    }
    let name = text(&info, "CFBundleExecutable").unwrap_or_default();
    if name.is_empty() || Path::new(name).file_name().is_none_or(|file| file != name) {
        bail!("executable must be a file inside the app bundle");
    }
    Ok(info)
}

fn require_device_binary(tool: &mut Tool<'_>, binary: &Path, refusal: &str) -> Result<()> {
    let platform = tool(&cmd("/usr/bin/xcrun vtool -show-build {}", &[&binary]))?;
    let platform = String::from_utf8_lossy(&platform);
    if !platform.contains("platform IOS\n") || platform.contains("IOSSIMULATOR") {
        bail!("{refusal}");
    }
    Ok(())
}

/// The bundle's Info.plist, if it is a static device app this packager can sign.
pub(crate) fn device_bundle_info(tool: &mut Tool<'_>, app: &Path) -> Result<Dictionary> {
    let info = bundle_identity(app)?;
    let executable = app.join(text(&info, "CFBundleExecutable").unwrap_or_default());
    require_device_binary(tool, &executable, "executable is not an iOS device binary")?;
    if app.join("PlugIns").exists() {
        bail!("app extensions require an explicit per-bundle profile");
    }
    if walk(app)?.iter().any(|path| path.is_symlink()) {
        bail!("symlinked bundle content is not supported by this static-app packager");
    }
    validate_frameworks(tool, app)?;
    Ok(info)
}

/// Only the pinned native discovery SDK may be embedded, never plug-ins.
fn validate_frameworks(tool: &mut Tool<'_>, app: &Path) -> Result<()> {
    let directory = app.join("Frameworks");
    if !directory.exists() {
        return Ok(());
    }
    let frameworks = glob(&directory, |_| true);
    let [framework] = &frameworks[..] else {
        bail!("only the pinned TailscaleKit may be embedded")
    };
    if !framework.ends_with("TailscaleKit.framework") {
        bail!("only the pinned TailscaleKit may be embedded");
    }
    let info: Dictionary = plist::from_file(framework.join("Info.plist"))?;
    let identity = [
        "CFBundleIdentifier",
        "CFBundleExecutable",
        "CFBundlePackageType",
    ];
    let identity = identity.map(|key| text(&info, key).unwrap_or_default());
    if identity != ["io.tailscale.Tailscale", "TailscaleKit", "FMWK"] {
        bail!("unexpected TailscaleKit framework identity");
    }
    let refusal = "embedded TailscaleKit must be an iOS device framework";
    require_device_binary(tool, &framework.join("TailscaleKit"), refusal)
}

/// The IPA: `out/Payload`'s tree, each entry keeping its mode.
fn write_ipa(out: &Path, ipa: &Path) -> Result<()> {
    let mut archive = zip::ZipWriter::new(File::create(ipa)?);
    for path in walk(&out.join("Payload"))? {
        let name = path
            .strip_prefix(out)?
            .to_str()
            .context("non-UTF-8 bundle path")?;
        let mode = fs::metadata(&path)?.permissions().mode();
        let options = SimpleFileOptions::default().unix_permissions(mode);
        let options = options.compression_method(zip::CompressionMethod::Deflated);
        if path.is_dir() {
            archive.add_directory(name, options)?;
        } else {
            archive.start_file(name, options)?;
            std::io::copy(&mut File::open(&path)?, &mut archive)?;
        }
    }
    archive.finish()?;
    Ok(())
}

/// An existing keychain file: never a fallback to the defaults.
fn checked_keychain(path: &Path) -> Result<PathBuf> {
    let keychain = path
        .canonicalize()
        .context(format!("no keychain {}", path.display()))?;
    if !keychain.is_file() {
        bail!("keychain must be an existing file");
    }
    Ok(keychain)
}

/// Check, sign and package the bundle; the public site directory.
pub(crate) fn package(tool: &mut Tool<'_>, args: &Args) -> Result<PathBuf> {
    let base_url = checked_base_url(&args.base_url)?;
    let keychain = args.keychain.as_deref().map(checked_keychain).transpose()?;
    let scope = |flag: &str| {
        keychain
            .iter()
            .flat_map(|k| [flag.to_owned(), k.arg()])
            .collect()
    };
    let decode = cmd("/usr/bin/security cms -D", &[]);
    let decode = [decode, scope("-k"), cmd("-i {}", &[&args.profile])].concat();
    let profile: Dictionary = plist::from_bytes(&tool(&decode)?)?;
    let entitlements = authorized_entitlements(&profile, &args.identity, SystemTime::now())?;
    require_devices(&profile, &args.devices)?;
    let info = device_bundle_info(tool, &args.app)?;
    fs::create_dir_all(args.out.parent().context("no parent")?)?;
    fs::create_dir(&args.out).context(args.out.display().to_string())?;
    let signed = args.out.join("Payload/Phux Rune.app");
    copy(&args.app, &signed, &[])?;
    fs::copy(&args.profile, signed.join("embedded.mobileprovision"))?;
    let xcent = args.out.join("entitlements.plist");
    plist::to_file_xml(&xcent, &entitlements)?;
    let sign = |rest: Vec<String>| {
        let head = cmd("/usr/bin/codesign --force --sign {}", &[&args.identity]);
        [head, scope("--keychain"), rest].concat()
    };
    // Frameworks inherit no app or keychain entitlements. Sign inside-out;
    // never --deep, which would guess executable ownership or provisioning.
    for framework in glob(&signed.join("Frameworks"), |name| {
        name.ends_with(".framework")
    }) {
        tool(&sign(cmd("--timestamp=none {}", &[&framework])))?;
        tool(&cmd(
            "/usr/bin/codesign --verify --strict {}",
            &[&framework],
        ))?;
    }
    let flags = "--entitlements {} --generate-entitlement-der --timestamp=none {}";
    tool(&sign(cmd(flags, &[&xcent, &signed])))?;
    tool(&cmd(
        "/usr/bin/codesign --verify --strict --deep {}",
        &[&signed],
    ))?;
    let shown = tool(&cmd(
        "/usr/bin/codesign -d --entitlements :- {}",
        &[&signed],
    ))?;
    if plist::from_bytes::<Dictionary>(&shown)? != entitlements {
        bail!("signed entitlements differ from the authorized profile");
    }
    let site = args.out.join("site");
    fs::create_dir(&site)?;
    write_ipa(&args.out, &site.join("PhuxRune.ipa"))?;
    let version = text(&info, "CFBundleVersion").context("no bundle version")?;
    let (manifest, page) = site_documents(&base_url, version)?;
    manifest.to_file_xml(site.join("manifest.plist"))?;
    fs::write(site.join("index.html"), page)?;
    Ok(site)
}
