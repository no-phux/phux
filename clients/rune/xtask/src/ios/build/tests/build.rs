//! `ios build`: identity, Info.plist and entitlements, the Rust and Swift
//! command shapes, and the native framework, privacy and notice packaging.

use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser as _;
use plist::{Dictionary, Value};
use serde_json::json;

use super::{Call, Fake, after, holds, temporary};
use crate::ios::build::app::{
    Args, BUNDLE_ID, Identity, bundle_plist, extension_plist, native_static_flags,
    simulator_entitlements,
};
use crate::ios::build::run::{Checkout, Env, Host, Step};
use crate::ios::build::steps::Build;
use crate::ios::build::tailnet::Payload;
use crate::paths;

fn parse(extra: &[&str]) -> Result<Args, clap::Error> {
    let head = ["ios build", "--out", "/abs", "--target", "device"];
    Args::try_parse_from(head.iter().chain(extra))
}

fn identity(extra: &[&str], version: &str) -> Identity {
    parse(extra).unwrap().identity(version)
}

pub(super) fn icons() -> Dictionary {
    let icon = json!({"CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}}});
    plist::to_value(&icon).unwrap().into_dictionary().unwrap()
}

/// Stand-ins for the App Intents step's tools; None for any other.
fn apple_tool(call: &Call) -> Option<String> {
    match call.name.as_str() {
        "find-swiftc" => Some("/toolchain/usr/bin/swiftc\n".into()),
        "xcode-version" => Some("Xcode 27.0\nBuild version 27A1\n".into()),
        "app-intents" => {
            let app = PathBuf::from(after(&call.command, "--output"));
            fs::create_dir_all(app.join("Metadata.appintents")).unwrap();
            fs::write(app.join("Metadata.appintents/extract.actionsdata"), "{}").unwrap();
            Some(String::new())
        }
        _ => None,
    }
}

#[test]
fn native_evidence_is_not_matched_by_desktop_release_artifact_glob() {
    let workflow = paths::repo().join(".github/workflows/rune-build.yml");
    let workflow = fs::read_to_string(workflow).unwrap();
    // The unsigned device bundle is a required sibling; both evidences stay
    // outside the signed release/feed `rune-*` set.
    for name in ["qualification-ios-native", "qualification-ios-device"] {
        assert!(workflow.contains(&format!("name: {name}")));
        assert!(!name.starts_with("rune-"));
    }
    assert!(workflow.contains("Test native tailnet trust, SSH and cancellation"));
    assert!(workflow.contains("--sdk macosx swift test"));
    assert!(workflow.contains("--force-resolved-versions"));
}

#[test]
fn native_flags_keep_order_quotes_and_duplicates() {
    let output =
        "noise\nnote: native-static-libs: -framework Security -lSystem \"-L/a path\" -lSystem\n";
    let expected = [
        "-framework",
        "Security",
        "-lSystem",
        "-L/a path",
        "-lSystem",
    ];
    assert_eq!(native_static_flags(output).unwrap(), expected);
}

#[test]
fn missing_empty_and_ambiguous_flags_fail_closed() {
    let outputs = [
        "",
        "note: native-static-libs: ",
        "native-static-libs: -la\nnative-static-libs: -lb",
    ];
    for output in outputs {
        assert!(native_static_flags(output).is_err(), "{output:?}");
    }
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

/// Leave a Blood engine under `root`, and answer as the build that made it.
fn engine(root: &Path) -> String {
    fs::create_dir_all(root.join("engine/lib")).unwrap();
    let archive = root.join("engine/lib/libghostty-vt.a");
    fs::write(archive, "blood failure at: ").unwrap();
    root.join("engine").display().to_string()
}

/// A checkout under `root` with a stale staticlib, and a host whose Rust
/// step replaces it and whose Apple tools answer as Xcode's.
fn linking_host(root: &Path) -> Fake {
    let (ios, rune) = (root.join("ios"), root.join("rune"));
    fs::create_dir_all(ios.join("Sources")).unwrap();
    fs::create_dir_all(ios.join("Assets/AccentColor.colorset")).unwrap();
    fs::create_dir_all(rune.join("assets/fonts")).unwrap();
    for file in [
        "Sources/Host.swift",
        "Bridge.h",
        "AppIcon.png",
        "Assets/AccentColor.colorset/Contents.json",
    ] {
        fs::write(ios.join(file), "").unwrap();
    }
    fs::write(rune.join("assets/fonts/Font.ttf"), "").unwrap();
    let stale = rune.join("target/aarch64-apple-ios-sim/debug/libphux_rune_ios.a");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, b"stale").unwrap();
    let blood = engine(root);
    let mut host = Fake::new(move |call| {
        let answer = match call.name.as_str() {
            "rust" => {
                let target = after(&call.command, "--target");
                let library = PathBuf::from(&call.env["CARGO_TARGET_DIR"]).join(target);
                let library = library.join("debug/libphux_rune_ios.a");
                assert_eq!(library, stale);
                assert!(!library.exists());
                assert_eq!(call.env["GHOSTTY_DIR"], blood);
                fs::write(&library, b"fresh").unwrap();
                "note: native-static-libs: -framework Security -lSystem -lSystem\n"
            }
            "assets" => {
                let app = PathBuf::from(after(&call.command, "--compile"));
                fs::write(app.join("Assets.car"), b"").unwrap();
                let partial = after(&call.command, "--output-partial-info-plist");
                plist::to_file_xml(partial, &icons()).unwrap();
                ""
            }
            "engine" => &blood,
            "sdk" => "/an sdk\n",
            "revision" => "abc123\n",
            "third-party-notices" => "bridge notices\n",
            _ => return Ok(apple_tool(call).unwrap_or_default()),
        };
        Ok(answer.to_owned())
    });
    host.layout.ios = ios;
    host.layout.rune = rune;
    let notices = "SDK notices".into();
    host.tailnet = Some(Payload {
        swift_flags: vec!["-lRuneTailnet".into()],
        notices,
        ..Payload::default()
    });
    host
}

#[test]
fn build_commands_real_staticlib_and_swift_link() {
    let (_dir, root) = temporary();
    let out = root.join("out");
    let mut host = linking_host(&root);
    let preview = identity(&[], "1.2.3");
    let app = Build::new(&mut host, &out, true, false)
        .unwrap()
        .app(&preview)
        .unwrap();
    let rust = host.command(|c| c.starts_with(&["cargo".into(), "rustc".into()]));
    assert!(holds(&rust, "--locked"));
    assert!(!holds(&rust, "") && !holds(&rust, "--release"));
    assert!(rust.ends_with(&["--".into(), "--print".into(), "native-static-libs".into()]));
    let engine = host.command(|c| holds(c, "blood-engine"));
    assert_eq!(engine.last().unwrap(), "ios-sim-arm64");
    let swift = host.command(|c| holds(c, "swiftc"));
    for flag in [
        "arm64-apple-ios26.0-simulator",
        "-strict-concurrency=complete",
        "-warnings-as-errors",
        "-lRuneTailnet",
        "__entitlements",
        "-Onone",
    ] {
        assert!(holds(&swift, flag), "{flag}");
    }
    assert_eq!(after(&swift, "-swift-version"), "6");
    assert_eq!(after(&swift, "-sdk"), "/an sdk");
    assert!(holds(
        &swift,
        &out.join("module-cache").display().to_string()
    ));
    let link = &swift[swift.iter().position(|a| a == "-Xlinker").unwrap()..];
    let expected = [
        "-Xlinker",
        "-framework",
        "-Xlinker",
        "Security",
        "-Xlinker",
        "-lSystem",
        "-Xlinker",
        "-lSystem",
    ];
    assert_eq!(link[..8], expected);
    assert!(host.calls.iter().any(|c| holds(&c.command, "--verify")));
    let signed = host.command(|c| holds(c, "--sign"));
    assert!(!holds(&signed, "--entitlements"));
    let entitlements = out.join("simulator-entitlements.plist");
    let entitlements: Dictionary = plist::from_file(entitlements).unwrap();
    let application = Value::from(format!("PHUXSIMDEV.{BUNDLE_ID}"));
    assert_eq!(
        entitlements.get("application-identifier"),
        Some(&application)
    );
    assert_eq!(
        entitlements.get("keychain-access-groups"),
        Some(&Value::from(vec![application]))
    );
    assert_eq!(app, out.join("Phux Rune.app"));
    let linked = out.join("cargo/aarch64-apple-ios-sim/debug/libphux_rune_ios.a");
    assert_eq!(fs::read(&linked).unwrap(), b"fresh");
    assert!(holds(&swift, &linked.display().to_string()));
    assert_evidence(&host, &swift, &out, &app);
    // A second build never overwrites the first.
    assert!(
        Build::new(&mut host, &out, true, false)
            .unwrap()
            .app(&preview)
            .is_err()
    );
}

#[test]
fn explicit_bridge_feature_reaches_the_build_and_notices() {
    let (_dir, root) = temporary();
    let out = root.join("out");
    let mut host = linking_host(&root);
    let preview = identity(&[], "1.2.3");
    let mut build = Build::new(&mut host, &out, true, false).unwrap();
    build.features = "opencode-view".into();
    let app = build.app(&preview).unwrap();
    let rust = host.command(|c| c.starts_with(&["cargo".into(), "rustc".into()]));
    assert_eq!(after(&rust, "--features"), "opencode-view");
    let metadata = host.command(|c| c.starts_with(&["cargo".into(), "metadata".into()]));
    assert_eq!(after(&metadata, "--features"), "opencode-view");
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("build.json")).unwrap()).unwrap();
    assert_eq!(report["features"], "opencode-view");
    assert!(app.join("THIRD-PARTY-NOTICES.txt").is_file());
}

/// The App Intents metadata step, and the evidence and bundle CI uploads.
fn assert_evidence(host: &Fake, swift: &[String], out: &Path, app: &Path) {
    // The Action Button's shortcut: constant values, then their metadata.
    assert_eq!(after(swift, "-module-name"), "PhuxRune");
    assert!(holds(swift, "-emit-const-values-path"));
    let intents = host.command(|c| holds(c, "appintentsmetadataprocessor"));
    assert_eq!(after(&intents, "--toolchain-dir"), "/toolchain");
    assert_eq!(after(&intents, "--xcode-version"), "27A1");
    assert_eq!(
        after(&intents, "--binary-file"),
        app.join("PhuxRune").display().to_string()
    );
    // The evidence CI uploads, and the bundle it describes.
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("build.json")).unwrap()).unwrap();
    assert_eq!(
        (report["revision"].as_str(), report["signed"].as_bool()),
        (Some("abc123"), Some(true))
    );
    assert_eq!(report["identity"]["version"], "1.2.3");
    assert_eq!(report["features"], "");
    let info: Dictionary = plist::from_file(app.join("Info.plist")).unwrap();
    assert_eq!(
        info.get("UIAppFonts"),
        Some(&Value::from(vec![Value::from("Font.ttf")]))
    );
    assert!(info.contains_key("CFBundleIcons"));
    let notices = fs::read_to_string(app.join("THIRD-PARTY-NOTICES.txt")).unwrap();
    assert_eq!(notices, "bridge notices\n\nSDK notices");
}

#[test]
fn command_runner_is_bounded_and_rooted() {
    let (_dir, out) = temporary();
    let env: Env = std::env::vars().collect();
    let step = |name, command: &[&str], timeout| {
        let command = command.iter().map(|s| (*s).to_owned()).collect();
        Step {
            name,
            command,
            env: &env,
            out: &out,
            timeout,
            stdout_only: true,
        }
    };
    // The argv goes to the OS as given, from the repository root: no shell.
    let pwd = Checkout.run(step("pwd", &["/bin/pwd"], 120)).unwrap();
    assert_eq!(
        Path::new(pwd.trim()).canonicalize().unwrap(),
        paths::repo().canonicalize().unwrap()
    );
    let logged: Vec<String> =
        serde_json::from_slice(&fs::read(out.join("pwd.command.json")).unwrap()).unwrap();
    assert_eq!(logged, ["/bin/pwd"]);
    let error = Checkout
        .run(step("slow", &["/bin/sleep", "5"], 1))
        .unwrap_err();
    assert!(format!("{error:#}").contains("timed out"), "{error:#}");
}

#[test]
fn release_device_rust_and_swift_targets() {
    let (_dir, out) = temporary();
    let library = out.join("cargo/aarch64-apple-ios/release/libphux_rune_ios.a");
    let blood = engine(&out);
    let mut host = Fake::new(move |call| {
        if call.name == "engine" {
            assert_eq!(call.command.last().unwrap(), "ios-arm64");
            return Ok(blood.clone());
        }
        assert_eq!(call.env["GHOSTTY_DIR"], blood);
        let target = PathBuf::from(&call.env["CARGO_TARGET_DIR"]);
        let produced = target.join("aarch64-apple-ios/release/libphux_rune_ios.a");
        fs::create_dir_all(produced.parent().unwrap()).unwrap();
        fs::write(&produced, b"").unwrap();
        Ok("native-static-libs: -lSystem".into())
    });
    let mut build = Build::new(&mut host, &out, false, true).unwrap();
    build.env.insert(
        "CARGO_TARGET_DIR".into(),
        out.join("target").display().to_string(),
    );
    let rust = build.rust("aarch64-apple-ios").unwrap();
    assert_eq!(
        rust,
        (library.clone(), vec!["-lSystem".to_owned()], "release")
    );
    assert!(library.is_file());
    assert!(holds(&host.calls.last().unwrap().command, "--release"));
    let mut host = Fake::new(|call| {
        let sdk = if call.name == "sdk" {
            "/device/sdk\n"
        } else {
            ""
        };
        Ok(apple_tool(call).unwrap_or_else(|| sdk.into()))
    });
    let preview = identity(&[], "1.0.0");
    let mut build = Build::new(&mut host, &out, false, true).unwrap();
    build
        .swift(&out.join("App"), &[], &library, vec![], &preview)
        .unwrap();
    let command = host.command(|c| holds(c, "swiftc"));
    for flag in ["arm64-apple-ios26.0", "iphoneos", "-O"] {
        assert!(holds(&command, flag), "{flag}");
    }
    assert!(!holds(&command, "__entitlements"));
}
