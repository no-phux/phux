//! `ios package-ota`: ad-hoc distribution stays fail-closed; device install
//! remains explicit.

use std::collections::VecDeque;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use plist::{Dictionary, Value};
use serde_json::json;
use sha1::{Digest as _, Sha1};

use super::{holds, plist_bytes, temporary};
use crate::ios::build::ota::{
    self, Args, BUNDLE_ID, Tool, authorized_entitlements, checked_base_url, require_devices,
    site_documents,
};
use crate::ios::build::run::{capture, hex};

const YEAR: Duration = Duration::from_hours(365 * 24);

fn identity() -> String {
    hex(&Sha1::digest(b"certificate")).to_uppercase()
}

fn dict(value: &serde_json::Value) -> Dictionary {
    plist::to_value(value).unwrap().into_dictionary().unwrap()
}

fn profile() -> Dictionary {
    let mut profile = dict(&json!({
        "TeamIdentifier": ["TEAM"], "ProvisionedDevices": ["owned-device"],
        "Entitlements": {"application-identifier": format!("TEAM.{BUNDLE_ID}"), "get-task-allow": false},
    }));
    let expires = plist::Date::from(SystemTime::now() + YEAR);
    profile.insert("ExpirationDate".into(), expires.into());
    let certificates = vec![Value::Data(b"certificate".to_vec())];
    profile.insert("DeveloperCertificates".into(), certificates.into());
    profile
}

fn with(mut value: Dictionary, key: &str, field: impl Into<Value>) -> Dictionary {
    value.insert(key.into(), field.into());
    value
}

fn entitlement(mut value: Dictionary, key: &str, field: impl Into<Value>) -> Dictionary {
    let entitlements = value
        .get_mut("Entitlements")
        .unwrap()
        .as_dictionary_mut()
        .unwrap();
    entitlements.insert(key.into(), field.into());
    value
}

fn entitlements(profile: &Dictionary) -> &Dictionary {
    profile
        .get("Entitlements")
        .unwrap()
        .as_dictionary()
        .unwrap()
}

fn authorized(profile: &Dictionary) -> bool {
    authorized_entitlements(profile, &identity(), SystemTime::now()).is_ok()
}

/// Run `body` with a tool that answers in order (or always with `always`),
/// recording every call.
fn recorded<T>(
    answers: Vec<Vec<u8>>,
    always: Option<&[u8]>,
    body: impl FnOnce(&mut Tool<'_>) -> T,
) -> (T, Vec<Vec<String>>) {
    let (mut answers, mut calls) = (VecDeque::from(answers), Vec::new());
    let result = body(&mut |argv: &[String]| {
        calls.push(argv.to_vec());
        Ok(always.map_or_else(
            || answers.pop_front().expect("an answer for every call"),
            <[u8]>::to_vec,
        ))
    });
    (result, calls)
}

const IOS: &[u8] = b"platform IOS\n";

fn signs(calls: &[Vec<String>]) -> Vec<&Vec<String>> {
    calls.iter().filter(|call| holds(call, "--sign")).collect()
}

fn bundle_fixture(root: &Path) -> Args {
    let app = root.join("unsigned.app");
    fs::create_dir(&app).unwrap();
    let info = json!({"CFBundleIdentifier": BUNDLE_ID, "CFBundleExecutable": "PhuxRune",
                      "CFBundleVersion": "0.1.5", "CFBundleSupportedPlatforms": ["iPhoneOS"]});
    plist::to_file_xml(app.join("Info.plist"), &info).unwrap();
    fs::write(app.join("PhuxRune"), b"actual-device-binary-fixture").unwrap();
    let profile = root.join("profile.mobileprovision");
    fs::write(&profile, b"signed-Apple-profile-fixture").unwrap();
    Args {
        app,
        profile,
        identity: identity(),
        keychain: None,
        devices: vec!["owned-device".into()],
        base_url: "https://host/private/".into(),
        out: root.join("output"),
    }
}

fn framework_info() -> serde_json::Value {
    json!({"CFBundleIdentifier": "io.tailscale.Tailscale", "CFBundleExecutable": "TailscaleKit", "CFBundlePackageType": "FMWK"})
}

fn framework_fixture(app: &Path) -> PathBuf {
    let framework = app.join("Frameworks/TailscaleKit.framework");
    fs::create_dir_all(&framework).unwrap();
    plist::to_file_xml(framework.join("Info.plist"), &framework_info()).unwrap();
    fs::write(framework.join("TailscaleKit"), b"device-dylib-fixture").unwrap();
    framework
}

fn answers(profile: &Dictionary, frameworks: usize) -> Vec<Vec<u8>> {
    let mut answers = vec![plist_bytes(profile)];
    answers.extend(vec![IOS.to_vec(); 1 + frameworks]);
    answers.extend(vec![vec![]; 2 + 2 * frameworks]);
    answers.push(plist_bytes(entitlements(profile)));
    answers
}

fn info(always: &[u8], app: &Path) -> anyhow::Result<Dictionary> {
    recorded(vec![], Some(always), |tool| {
        ota::device_bundle_info(tool, app)
    })
    .0
}

#[test]
fn bundle_identity_matches_native_build_and_qualification() {
    assert_eq!(crate::ios::build::app::BUNDLE_ID, BUNDLE_ID);
    assert_eq!(crate::ios::qualify::BUNDLE_ID, BUNDLE_ID);
}

#[test]
fn exact_unexpired_profile_authorizes_local_identity() {
    let value = profile();
    let authorized = authorized_entitlements(&value, &identity(), SystemTime::now()).unwrap();
    assert_eq!(&authorized, entitlements(&value));
}

#[test]
fn requested_device_must_actually_be_in_profile() {
    require_devices(&profile(), &["owned-device".into()]).unwrap();
    for requested in [
        &[][..],
        &["another-phone"],
        &["owned-device", "another-phone"],
    ] {
        let requested: Vec<String> = requested.iter().map(|d| (*d).to_owned()).collect();
        assert!(
            require_devices(&profile(), &requested).is_err(),
            "{requested:?}"
        );
    }
}

#[test]
fn rejects_expired_store_enterprise_development_and_wrong_certificate() {
    let expired = plist::Date::from(SystemTime::UNIX_EPOCH + Duration::from_hours(438_288));
    let refused: [(&str, Value); 5] = [
        ("ExpirationDate", expired.into()),
        ("ProvisionedDevices", Value::Array(vec![])),
        ("ProvisionsAllDevices", true.into()),
        (
            "DeveloperCertificates",
            vec![Value::Data(b"another certificate".to_vec())].into(),
        ),
        ("TeamIdentifier", vec![Value::from("OTHER")].into()),
    ];
    for (field, value) in refused {
        assert!(!authorized(&with(profile(), field, value)), "{field}");
    }
    assert!(!authorized(&entitlement(profile(), "get-task-allow", true)));
}

#[test]
fn rejects_wildcard_or_other_application() {
    for identifier in [
        "TEAM.*".to_owned(),
        "TEAM.other".to_owned(),
        format!("OTHER.{BUNDLE_ID}"),
    ] {
        assert!(
            !authorized(&entitlement(
                profile(),
                "application-identifier",
                identifier.clone()
            )),
            "{identifier}"
        );
    }
}

#[test]
fn https_url_without_credentials_or_query_is_required() {
    let refused = [
        "http://host/a",
        "https:///a",
        "https://user:pass@host/a",
        "https://@host/a",
        "https://host/a?secret=x",
        "https://host/a#fragment",
    ];
    for value in refused {
        assert!(checked_base_url(value).is_err(), "{value}");
    }
    assert_eq!(
        checked_base_url("https://host/private").unwrap(),
        "https://host/private/"
    );
}

#[test]
fn malformed_authorities_are_refused_before_any_apple_tool_or_output() {
    let (_dir, root) = temporary();
    let mut args = bundle_fixture(&root);
    for base in [
        "https://[::1/private/",
        "https://::1/private/",
        "https://[::1]]/private/",
        "https://host]/private/",
        "https://[host]/private/",
        "https://[192.0.2.1]/private/",
        "https://[:::1]/private/",
        "https://[::ffff:999.0.2.1]/private/",
        "https://[::1]suffix/private/",
        "https://[::1]:bad/private/",
        "https://[::1]:65536/private/",
        "https://host:bad/private/",
        "https://host:65536/private/",
        "https://host:/private/",
        "https://host:+443/private/",
        "https://host:443:443/private/",
        "https://host name/private/",
        "https://host\\other/private/",
    ] {
        args.base_url = base.to_owned();
        let (result, calls) = recorded(vec![], None, |tool| ota::package(tool, &args));
        assert!(
            result.unwrap_err().to_string().contains("base URL"),
            "{base}"
        );
        assert!(calls.is_empty(), "{base}");
        assert!(!args.out.exists(), "{base}");
        assert!(site_documents(base, "1").is_err(), "{base}");
    }
}

#[test]
fn valid_ipv6_mapped_hosts_and_ports_preserve_original_url_bytes() {
    for base in [
        "https://[::1]/private/",
        "https://[2001:DB8::1]:443/private/",
        "https://[::ffff:192.0.2.1]:8443/private/",
        "https://host:65535/private/",
        "HTTPS://EXAMPLE.com:0443/a%2Fb/",
    ] {
        assert_eq!(checked_base_url(base).unwrap(), base);
        let (manifest, _) = site_documents(base, "1").unwrap();
        let json = serde_json::to_value(&manifest).unwrap();
        assert_eq!(
            json["items"][0]["assets"][0]["url"],
            format!("{base}PhuxRune.ipa")
        );
    }
}

#[test]
fn manifest_uses_exact_bundle_and_private_https_assets() {
    let (manifest, page) = site_documents("https://host/private", "0.1.5").unwrap();
    assert_eq!(
        plist::from_bytes::<Value>(&plist_bytes(&manifest)).unwrap(),
        manifest
    );
    let expected = json!({"items": [{
        "assets": [{"kind": "software-package", "url": "https://host/private/PhuxRune.ipa"}],
        "metadata": {"bundle-identifier": BUNDLE_ID, "bundle-version": "0.1.5", "kind": "software", "title": "Phux Rune"},
    }]});
    assert_eq!(manifest, plist::to_value(&expected).unwrap());
    assert!(page.contains("itms-services://?action=download-manifest&amp;url="));
    assert!(page.contains("https%3A%2F%2Fhost%2Fprivate%2Fmanifest.plist"));
}

#[test]
fn ota_documents_json_preserves_shared_renderer_bytes_and_escaping() {
    let base = "HTTPS://HOST:0443/private/a%2Fb&quote'/";
    let version = "<&\"'✓";
    let (manifest, html) = site_documents(base, version).unwrap();
    let rendered = super::super::ota_documents::render(base, version).unwrap();
    let rendered: serde_json::Value = serde_json::from_str(&rendered).unwrap();
    assert_eq!(rendered.as_object().unwrap().len(), 3);
    assert_eq!(rendered["schema"], 1);
    assert_eq!(
        rendered["html"].as_str().unwrap().as_bytes(),
        html.as_bytes()
    );
    let xml = rendered["manifest_xml"].as_str().unwrap();
    assert_eq!(xml.as_bytes(), plist_bytes(&manifest));
    assert_eq!(
        plist::from_bytes::<Value>(xml.as_bytes()).unwrap(),
        manifest
    );
    assert!(html.contains("&lt;&amp;&quot;&#x27;✓"));
    assert!(html.contains("a%252Fb%26quote%27%2Fmanifest.plist"));
    assert!(super::super::ota_documents::render("https://[::1/private/", version).is_err());
}

#[test]
fn missing_device_list_and_extra_signed_entitlements_fail_closed() {
    let mut value = profile();
    value.remove("ProvisionedDevices");
    assert!(!authorized(&value));
    let (_dir, root) = temporary();
    let args = bundle_fixture(&root);
    let extra = entitlement(profile(), "get-task-allow", true);
    let mut answers = answers(&profile(), 0);
    *answers.last_mut().unwrap() = plist_bytes(entitlements(&extra));
    let (result, _) = recorded(answers, None, |tool| ota::package(tool, &args));
    assert!(result.unwrap_err().to_string().contains("differ"));
}

#[test]
fn package_preserves_executable_profile_entitlements_and_ipa_layout() {
    let (_dir, root) = temporary();
    let args = bundle_fixture(&root);
    let value = profile();
    let (site, calls) = recorded(answers(&value, 0), None, |tool| ota::package(tool, &args));
    let site = site.unwrap();
    let rendered = super::super::ota_documents::render(&args.base_url, "0.1.5").unwrap();
    let rendered: serde_json::Value = serde_json::from_str(&rendered).unwrap();
    assert_eq!(
        fs::read(site.join("manifest.plist")).unwrap(),
        rendered["manifest_xml"].as_str().unwrap().as_bytes()
    );
    assert_eq!(
        fs::read(site.join("index.html")).unwrap(),
        rendered["html"].as_str().unwrap().as_bytes()
    );
    let mut names: Vec<String> = fs::read_dir(&site)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["PhuxRune.ipa", "index.html", "manifest.plist"]);
    assert!(holds(&calls[2], "--generate-entitlement-der"));
    assert!(!holds(&calls[0], "-k") && !holds(&calls[2], "--keychain"));
    let mut archive =
        zip::ZipArchive::new(fs::File::open(site.join("PhuxRune.ipa")).unwrap()).unwrap();
    let mut read = |name: &str| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    assert_eq!(
        read("Payload/Phux Rune.app/PhuxRune"),
        b"actual-device-binary-fixture"
    );
    assert_eq!(
        read("Payload/Phux Rune.app/embedded.mobileprovision"),
        fs::read(&args.profile).unwrap()
    );
    let executable = archive
        .by_name("Payload/Phux Rune.app/PhuxRune")
        .unwrap()
        .unix_mode()
        .unwrap();
    let original = std::os::unix::fs::PermissionsExt::mode(
        &fs::metadata(args.app.join("PhuxRune"))
            .unwrap()
            .permissions(),
    );
    assert_eq!(executable & 0o777, original & 0o777);
    let written: Dictionary = plist::from_file(args.out.join("entitlements.plist")).unwrap();
    assert_eq!(&written, entitlements(&value));
}

#[test]
fn device_bundle_rejects_simulator_symlinks_and_missing_metadata() {
    let (_dir, root) = temporary();
    let app = bundle_fixture(&root).app;
    assert!(info(b"platform IOSSIMULATOR\n", &app).is_err());
    std::os::unix::fs::symlink(app.join("PhuxRune"), app.join("linked-resource")).unwrap();
    assert!(info(IOS, &app).unwrap_err().to_string().contains("symlink"));
    plist::to_file_xml(
        app.join("Info.plist"),
        &json!({"CFBundleIdentifier": BUNDLE_ID}),
    )
    .unwrap();
    let (error, _) = recorded(vec![], None, |tool| ota::device_bundle_info(tool, &app));
    assert!(error.unwrap_err().to_string().contains("metadata"));
}

#[test]
fn tool_failure_preserves_diagnostic_without_mixing_successful_plist_stdout() {
    let failing = [
        "/bin/sh",
        "-c",
        "echo plist; echo 'keychain locked' >&2; exit 1",
    ]
    .map(str::to_owned);
    let error = capture(&failing, None, 30).unwrap_err().to_string();
    assert!(
        error.contains("keychain locked") && !error.contains("plist"),
        "{error}"
    );
    let echo = ["/bin/echo", "plist"].map(str::to_owned);
    assert_eq!(capture(&echo, None, 30).unwrap(), b"plist\n");
}

#[test]
fn only_known_device_framework_is_admitted() {
    let (_dir, root) = temporary();
    let app = bundle_fixture(&root).app;
    let framework = framework_fixture(&app);
    info(IOS, &app).unwrap();
    let answers = vec![IOS.to_vec(), b"platform IOSSIMULATOR\n".to_vec()];
    let (error, _) = recorded(answers, None, |tool| ota::device_bundle_info(tool, &app));
    assert!(error.unwrap_err().to_string().contains("device framework"));
    fs::create_dir(framework.parent().unwrap().join("Unexpected.framework")).unwrap();
    assert!(
        info(IOS, &app)
            .unwrap_err()
            .to_string()
            .contains("only the pinned")
    );
}

#[test]
fn framework_is_signed_inside_out_without_app_entitlements() {
    let (_dir, root) = temporary();
    let args = bundle_fixture(&root);
    framework_fixture(&args.app);
    let (site, calls) = recorded(answers(&profile(), 1), None, |tool| {
        ota::package(tool, &args)
    });
    site.unwrap();
    let signs = signs(&calls);
    assert_eq!(signs.len(), 2);
    assert!(signs[0].last().unwrap().ends_with("TailscaleKit.framework"));
    assert!(!holds(signs[0], "--entitlements") && !holds(signs[0], "--deep"));
    assert!(holds(signs[1], "--entitlements"));
    assert!(
        calls
            .iter()
            .any(|c| holds(c, "--deep") && holds(c, "--verify"))
    );
}

#[test]
fn framework_identity_and_symlinks_fail_closed() {
    let (_dir, root) = temporary();
    let app = bundle_fixture(&root).app;
    let info_path = framework_fixture(&app).join("Info.plist");
    for field in [
        "CFBundleIdentifier",
        "CFBundleExecutable",
        "CFBundlePackageType",
    ] {
        let mut changed = framework_info();
        changed[field] = json!("unexpected");
        plist::to_file_xml(&info_path, &changed).unwrap();
        assert!(
            info(IOS, &app)
                .unwrap_err()
                .to_string()
                .contains("framework identity"),
            "{field}"
        );
    }
    plist::to_file_xml(&info_path, &framework_info()).unwrap();
    std::os::unix::fs::symlink("TailscaleKit", info_path.with_file_name("unexpected-link"))
        .unwrap();
    assert!(
        info(IOS, &app)
            .unwrap_err()
            .to_string()
            .contains("symlinked")
    );
}

#[test]
fn explicit_keychain_scopes_decode_and_all_signatures_without_changing_defaults() {
    let (_dir, root) = temporary();
    let mut args = bundle_fixture(&root);
    framework_fixture(&args.app);
    let keychain = root.join("login keychain-db");
    fs::write(&keychain, b"existing-keychain-fixture").unwrap();
    args.keychain = Some(keychain.clone());
    let (site, calls) = recorded(answers(&profile(), 1), None, |tool| {
        ota::package(tool, &args)
    });
    site.unwrap();
    let resolved = keychain.canonicalize().unwrap().display().to_string();
    let profile = args.profile.display().to_string();
    assert_eq!(
        calls[0],
        [
            "/usr/bin/security",
            "cms",
            "-D",
            "-k",
            &resolved,
            "-i",
            &profile
        ]
    );
    let signs = signs(&calls);
    assert_eq!(signs.len(), 2);
    assert!(
        signs
            .iter()
            .all(|sign| super::after(sign, "--keychain") == resolved)
    );
    assert!(!holds(signs[0], "--entitlements") && holds(signs[1], "--generate-entitlement-der"));
    assert!(
        calls
            .iter()
            .any(|c| holds(c, "--verify") && holds(c, "--deep"))
    );
    assert!(
        !calls
            .iter()
            .any(|c| holds(c, "default-keychain") || holds(c, "list-keychains"))
    );
}

#[test]
fn missing_or_directory_keychain_never_falls_back_to_defaults() {
    let (_dir, root) = temporary();
    let mut args = bundle_fixture(&root);
    for (keychain, refusal) in [
        (root.join("missing"), "no keychain"),
        (root.clone(), "existing file"),
    ] {
        args.keychain = Some(keychain);
        let (result, calls) = recorded(vec![], None, |tool| ota::package(tool, &args));
        assert!(result.unwrap_err().to_string().contains(refusal));
        assert!(calls.is_empty());
    }
    assert!(!args.out.exists());
}
