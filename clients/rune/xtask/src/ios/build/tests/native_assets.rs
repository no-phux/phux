//! The native assets: command output, the icon and launch colour, the
//! tailnet SDK's frameworks and notices, and the privacy manifest.

use std::fs;
use std::path::PathBuf;

use plist::{Dictionary, Value};
use serde_json::json;

use super::build::icons;
use super::{Fake, after, holds, temporary};
use crate::ios::build::run::{Checkout, Env, Host, Step};
use crate::ios::build::steps::Build;
use crate::ios::build::tailnet::Payload;
use crate::paths;

#[test]
fn parsed_command_output_is_never_contaminated_by_diagnostics() {
    let (_dir, out) = temporary();
    let env = Env::new();
    let command = [
        "/bin/sh",
        "-c",
        "echo '/a path'; echo 'warning: diagnostic' >&2",
    ]
    .map(str::to_owned);
    let step = |name, stdout_only| {
        let command = command.to_vec();
        Step {
            name,
            command,
            env: &env,
            out: &out,
            timeout: 120,
            stdout_only,
        }
    };
    assert_eq!(Checkout.run(step("parsed", true)).unwrap(), "/a path\n");
    let diagnostics = fs::read_to_string(out.join("parsed.stderr.log")).unwrap();
    assert_eq!(diagnostics, "warning: diagnostic\n");
    let combined = Checkout.run(step("compiler", false)).unwrap();
    assert!(combined.contains("/a path") && combined.contains("warning: diagnostic"));
}

#[test]
fn icon_and_launch_colour_are_compiled_for_the_target_or_fail() {
    for (sim, platform) in [(true, "iphonesimulator"), (false, "iphoneos")] {
        let (_dir, out) = temporary();
        let app = out.join("App");
        fs::create_dir(&app).unwrap();
        let mut host = Fake::new(move |call| {
            let command = &call.command;
            assert_eq!(after(command, "--platform"), platform);
            assert_eq!(after(command, "--app-icon"), "AppIcon");
            assert_eq!(after(command, "--accent-color"), "AccentColor");
            let devices = command
                .windows(2)
                .filter(|pair| pair[0] == "--target-device");
            assert_eq!(
                devices.map(|pair| pair[1].as_str()).collect::<Vec<_>>(),
                ["iphone"]
            );
            fs::write(
                PathBuf::from(after(command, "--compile")).join("Assets.car"),
                b"",
            )
            .unwrap();
            plist::to_file_xml(after(command, "--output-partial-info-plist"), &icons()).unwrap();
            Ok(String::new())
        });
        let assets = Build::new(&mut host, &out, sim, false)
            .unwrap()
            .compile_assets(&app);
        assert_eq!(assets.unwrap(), icons());
        let (ios, catalog) = (paths::ios(), out.join("Assets.xcassets"));
        let read = |path: PathBuf| fs::read(path).unwrap();
        assert_eq!(
            read(catalog.join("AppIcon.appiconset/AppIcon.png")),
            read(ios.join("AppIcon.png"))
        );
        let json =
            |path: PathBuf| serde_json::from_slice::<serde_json::Value>(&read(path)).unwrap();
        let accent = json(catalog.join("AccentColor.colorset/Contents.json"));
        // The brand's colourset, unchanged.
        assert_eq!(
            accent,
            json(ios.join("Assets/AccentColor.colorset/Contents.json"))
        );
        let contrast = json!([{"appearance": "contrast", "value": "high"}]);
        assert!(
            accent["colors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["appearances"] == contrast)
        );
        let colour = json(catalog.join("LaunchGround.colorset/Contents.json"));
        let components = json!({"red": "0x09", "green": "0x0A", "blue": "0x0C", "alpha": "1.000"});
        assert_eq!(colour["colors"][0]["color"]["components"], components);
        let mut silent = Fake::new(|_| Ok(String::new()));
        plist::to_file_xml(out.join("assets-info.plist"), &Dictionary::new()).unwrap();
        let assets = Build::new(&mut silent, &out, sim, false)
            .unwrap()
            .compile_assets(&app);
        assert!(assets.is_err());
    }
}

#[test]
fn tailnet_framework_resources_notices_and_inside_out_simulator_signing() {
    for sim in [true, false] {
        let (_dir, root) = temporary();
        let app = root.join("App");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("THIRD-PARTY-NOTICES.txt"), "Cargo notices\n").unwrap();
        let (framework, resource, bundle) = (
            root.join("TailscaleKit.framework"),
            root.join("PrivacyInfo.xcprivacy"),
            root.join("NIOPrivacy.bundle"),
        );
        fs::create_dir(&framework).unwrap();
        fs::write(framework.join("TailscaleKit"), b"fixture").unwrap();
        fs::write(&resource, "privacy fixture").unwrap();
        fs::create_dir(&bundle).unwrap();
        fs::write(bundle.join("Info.plist"), "bundle fixture").unwrap();
        let payload = Payload {
            swift_flags: vec![],
            frameworks: vec![framework],
            resources: vec![resource, bundle],
            notices: "Swift and Go notices\n".into(),
        };
        let mut host = Fake::new(|_| Ok(String::new()));
        Build::new(&mut host, &root, sim, false)
            .unwrap()
            .embed_tailnet(&app, &payload)
            .unwrap();
        assert!(
            app.join("Frameworks/TailscaleKit.framework/TailscaleKit")
                .is_file()
        );
        assert!(app.join("PrivacyInfo.xcprivacy").is_file());
        assert!(app.join("NIOPrivacy.bundle/Info.plist").is_file());
        let notices = fs::read_to_string(app.join("THIRD-PARTY-NOTICES.txt")).unwrap();
        assert_eq!(notices, "Cargo notices\n\nSwift and Go notices\n");
        assert_eq!(host.calls.len(), usize::from(sim));
        if let Some(call) = host.calls.last() {
            assert!(!holds(&call.command, "--entitlements"));
            let signed = app.join("Frameworks/TailscaleKit.framework");
            assert_eq!(call.command.last(), Some(&signed.display().to_string()));
        }
    }
}

#[test]
fn notices_are_resolved_from_native_bridge_not_desktop() {
    let (_dir, out) = temporary();
    let app = out.join("App");
    fs::create_dir(&app).unwrap();
    let mut answers = vec!["native notices\n", "{\"resolve\": {}}"];
    let mut host = Fake::new(move |_| Ok(answers.pop().unwrap().to_owned()));
    let mut build = Build::new(&mut host, &out, true, false).unwrap();
    let fonts = build.copy_resources(&app, "aarch64-apple-ios-sim").unwrap();
    let metadata = &host.calls[0].command;
    let bridge = paths::ios().join("bridge/Cargo.toml");
    assert_eq!(metadata.last(), Some(&bridge.display().to_string()));
    assert!(holds(metadata, "--locked"));
    let script = &host.calls[1].command[2];
    assert!(script.contains("phux-rune-ios"));
    assert!(script.contains("renderNotices(crates, read, 'Phux Rune') + identityNotices()"));
    assert_eq!(
        fs::read_to_string(app.join("THIRD-PARTY-NOTICES.txt")).unwrap(),
        "native notices\n"
    );
    assert!(fonts.iter().any(|font| font == "Inter.ttf"));
    assert!(app.join("LICENSE").is_file() && app.join("Inter.ttf").is_file());
}

#[test]
fn opencode_bridge_feature_is_opt_in_and_ci_uses_it_for_the_simulator() {
    let manifest = fs::read_to_string(paths::ios().join("bridge/Cargo.toml")).unwrap();
    let manifest: toml::Table = toml::from_str(&manifest).unwrap();
    let features = manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .expect("bridge features");
    let default = features.get("default");
    assert!(
        default.is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)),
        "the native bridge must not enable opencode-view by default"
    );
    let opencode = features
        .get("opencode-view")
        .and_then(toml::Value::as_array)
        .expect("the bridge's opencode-view feature");
    assert!(
        opencode
            .iter()
            .any(|v| v.as_str() == Some("phux-rune/opencode-view"))
    );

    let workflow =
        fs::read_to_string(paths::repo().join(".github/workflows/rune-build.yml")).unwrap();
    let simulator = workflow
        .lines()
        .find(|line| line.contains("--target simulator"))
        .expect("the simulator build");
    assert!(
        simulator.contains("--features opencode-view"),
        "the simulator qualification app links the bridge feature: {simulator}"
    );
    let device = workflow
        .lines()
        .find(|line| line.contains("--target device"))
        .expect("the device build");
    assert!(
        !device.contains("--features opencode-view"),
        "a plain device build stays off: {device}"
    );
}

#[test]
fn privacy_manifest_covers_first_party_preferences_and_embedded_runtime() {
    let manifest: Dictionary =
        plist::from_file(paths::ios().join("Tailnet/PrivacyInfo.xcprivacy")).unwrap();
    let types = manifest
        .get("NSPrivacyAccessedAPITypes")
        .unwrap()
        .as_array()
        .unwrap();
    let reasons = |category: &str| -> Vec<Value> {
        let wanted = Value::from(format!("NSPrivacyAccessedAPICategory{category}"));
        let item = types
            .iter()
            .rev()
            .find(|i| i.as_dictionary().unwrap().get("NSPrivacyAccessedAPIType") == Some(&wanted));
        let item = item.unwrap().as_dictionary().unwrap();
        item.get("NSPrivacyAccessedAPITypeReasons")
            .unwrap()
            .as_array()
            .unwrap()
            .clone()
    };
    for (category, reason) in [
        ("UserDefaults", "CA92.1"),
        ("FileTimestamp", "C617.1"),
        ("SystemBootTime", "35F9.1"),
        ("DiskSpace", "E174.1"),
    ] {
        assert!(
            reasons(category).contains(&Value::from(reason)),
            "{category}"
        );
    }
    assert_eq!(
        manifest.get("NSPrivacyTracking").unwrap().as_boolean(),
        Some(false)
    );
}
