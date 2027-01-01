//! `ios build`: identity, Info.plist, entitlements and their arguments.

use clap::Parser as _;
use plist::{Dictionary, Value};
use serde_json::json;

use crate::ios::build::app::{
    Args, BUNDLE_ID, Identity, bundle_plist, extension_plist, simulator_entitlements,
};

fn parse(extra: &[&str]) -> Result<Args, clap::Error> {
    let head = ["ios build", "--out", "/abs", "--target", "device"];
    Args::try_parse_from(head.iter().chain(extra))
}

pub(super) fn identity(extra: &[&str], version: &str) -> Identity {
    parse(extra).unwrap().identity(version)
}

pub(super) fn icons() -> Dictionary {
    let icon = json!({"CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}}});
    plist::to_value(&icon).unwrap().into_dictionary().unwrap()
}

#[test]
fn plist_deployment_and_bundle_contract() {
    for (sim, platform) in [(true, "iPhoneSimulator"), (false, "iPhoneOS")] {
        let preview = identity(&[], "1.2.3-beta");
        let info = bundle_plist(&preview, sim, &["Font.ttf".into()], Dictionary::new()).unwrap();
        let get = |key: &str| info.get(key).unwrap();
        assert_eq!(get("CFBundleIdentifier").as_string(), Some(BUNDLE_ID));
        assert_eq!(get("MinimumOSVersion").as_string(), Some("26.0"));
        assert_eq!(get("CFBundleVersion").as_string(), Some("1.2.3"));
        assert_eq!(
            get("CFBundleSupportedPlatforms"),
            &Value::from(vec![Value::from(platform)])
        );
        let schemes = &get("CFBundleURLTypes").as_array().unwrap()[0];
        let schemes = schemes
            .as_dictionary()
            .unwrap()
            .get("CFBundleURLSchemes")
            .unwrap();
        assert_eq!(schemes, &Value::from(vec![Value::from("phux-rune")]));
        assert!(info.contains_key("NSCameraUsageDescription"));
        assert!(info.contains_key("NSLocalNetworkUsageDescription"));
        assert_eq!(
            get("ITSAppUsesNonExemptEncryption").as_boolean(),
            Some(false)
        );
        let launch = get("UILaunchScreen").as_dictionary().unwrap();
        assert_eq!(
            launch.get("UIColorName").unwrap().as_string(),
            Some("LaunchGround")
        );
        // A portrait phone form only.
        assert_eq!(get("UIDeviceFamily"), &Value::from(vec![Value::from(1)]));
        assert_eq!(
            get("CADisableMinimumFrameDurationOnPhone").as_boolean(),
            Some(true)
        );
        let bytes = super::plist_bytes(&info);
        assert_eq!(plist::from_bytes::<Dictionary>(&bytes).unwrap(), info);
    }
    let info = bundle_plist(&identity(&[], "1.0.0"), false, &[], icons()).unwrap();
    assert_eq!(info.get("CFBundleIcons"), icons().get("CFBundleIcons"));
}

const DISTRIBUTOR: [&str; 12] = [
    "--bundle-id",
    "dev.phux.mobile",
    "--display-name",
    "phux",
    "--url-scheme",
    "phux",
    "--url-scheme",
    "phux-rune",
    "--version",
    "0.5.0",
    "--build-number",
    "812",
];

#[test]
fn distributor_identity_replaces_the_preview_identity() {
    let info = bundle_plist(
        &identity(&DISTRIBUTOR, "9.9.9"),
        false,
        &[],
        Dictionary::new(),
    );
    let info = info.unwrap();
    let text = |key: &str| info.get(key).unwrap().as_string().unwrap().to_owned();
    assert_eq!(text("CFBundleIdentifier"), "dev.phux.mobile");
    assert_eq!(
        (text("CFBundleName"), text("CFBundleDisplayName")),
        ("phux".into(), "phux".into())
    );
    let versions = (text("CFBundleShortVersionString"), text("CFBundleVersion"));
    assert_eq!(versions, ("0.5.0".into(), "812".into()));
    let types = json!([{"CFBundleURLName": "dev.phux.mobile.pairing",
                        "CFBundleURLSchemes": ["phux", "phux-rune"]}]);
    assert_eq!(
        info.get("CFBundleURLTypes"),
        Some(&plist::to_value(&types).unwrap())
    );
    let entitlements = simulator_entitlements("dev.phux.mobile", None, false);
    assert_eq!(
        entitlements["application-identifier"],
        "PHUXSIMDEV.dev.phux.mobile"
    );
}

#[test]
fn widgets_need_an_app_group_both_bundles_name() {
    let plain = bundle_plist(&identity(&[], "1.0.0"), false, &[], Dictionary::new()).unwrap();
    assert!(!plain.contains_key("NSSupportsLiveActivities"));
    assert!(!plain.contains_key("PhuxAppGroup"));
    let grouped = identity(
        &[
            "--bundle-id",
            "dev.phux.mobile",
            "--app-group",
            "group.dev.phux.mobile",
        ],
        "1.0.0",
    );
    let info = bundle_plist(&grouped, false, &[], Dictionary::new()).unwrap();
    assert_eq!(
        info.get("NSSupportsLiveActivities").unwrap().as_boolean(),
        Some(true)
    );
    let extension = extension_plist(&grouped, false).unwrap();
    assert_eq!(extension.get("PhuxAppGroup"), info.get("PhuxAppGroup"));
    // The store refuses an extension outside its app's identifier or version.
    let id = extension.get("CFBundleIdentifier").unwrap().as_string();
    assert_eq!(id, Some("dev.phux.mobile.agentstatus"));
    for key in [
        "CFBundleShortVersionString",
        "CFBundleVersion",
        "MinimumOSVersion",
    ] {
        assert_eq!(extension.get(key), info.get(key), "{key}");
    }
    let group = Some("group.dev.phux.mobile");
    let entitlements = simulator_entitlements("dev.phux.mobile.agentstatus", group, false);
    let groups = &entitlements["com.apple.security.application-groups"];
    assert_eq!(groups, &json!(["group.dev.phux.mobile"]));
    for bad in ["dev.phux.mobile", "group.", "group"] {
        let error = parse(&["--app-group", bad]).unwrap_err();
        assert_eq!(error.exit_code(), 2, "{bad}");
        assert!(
            error.to_string().contains("not a valid App Group"),
            "{error}"
        );
    }
}

#[test]
fn identity_arguments_reject_malformed_values() {
    let refusals = [
        ("--bundle-id", "nodots"),
        ("--bundle-id", "a..b"),
        ("--url-scheme", "Phux"),
        ("--url-scheme", "1phux"),
        ("--version", "v1"),
        ("--build-number", "1-beta"),
        ("--display-name", "a/b"),
        ("--display-name", ""),
        ("--live-gateway", "https://gateway.example/fn"),
        ("--out", "relative"),
    ];
    for (flag, value) in refusals {
        assert_eq!(
            parse(&[flag, value]).unwrap_err().exit_code(),
            2,
            "{flag} {value}"
        );
    }
    let accepted = identity(
        &["--build-number", "812", "--version", "0.5.0-rc.1"],
        "1.0.0",
    );
    assert_eq!(
        (accepted.build_number.as_str(), accepted.version.as_str()),
        ("812", "0.5.0-rc.1")
    );
    let gateway = [
        "--app-group",
        "group.a",
        "--live-gateway",
        "https://gateway.example/fn",
    ];
    assert_eq!(
        identity(&gateway, "1.0.0").live_gateway.as_deref(),
        Some(gateway[3])
    );
}

#[test]
fn associated_domains_reach_the_plist_signing_reads() {
    let plain = bundle_plist(&identity(&[], "1.0.0"), false, &[], Dictionary::new()).unwrap();
    assert!(!plain.contains_key("PhuxAssociatedDomains"));
    let linked = identity(&["--associated-domain", "applinks:phux.sh"], "1.0.0");
    let info = bundle_plist(&linked, false, &[], Dictionary::new()).unwrap();
    assert_eq!(
        info.get("PhuxAssociatedDomains"),
        Some(&Value::Array(vec!["applinks:phux.sh".into()]))
    );
    for bad in [
        "phux.sh",
        "applinks:",
        "applinks:phux",
        "webcredentials:phux.sh",
    ] {
        let error = parse(&["--associated-domain", bad]).unwrap_err();
        assert!(
            error.to_string().contains("not a valid associated domain"),
            "{bad}: {error}"
        );
    }
}
