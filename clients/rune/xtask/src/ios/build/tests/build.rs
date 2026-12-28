//! `ios build`: the Rust and Swift command shapes, the engine they link, and
//! the evidence and bundle a build leaves.

use std::fs;
use std::path::{Path, PathBuf};

use plist::{Dictionary, Value};

use super::identity::{icons, identity};
use super::{Call, Fake, after, holds, temporary};
use crate::ios::build::app::{BUNDLE_ID, native_static_flags};
use crate::ios::build::run::{Checkout, Env, Host, Step};
use crate::ios::build::steps::Build;
use crate::ios::build::tailnet::Payload;
use crate::paths;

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
    fs::create_dir_all(rune.join("ios/Settings.bundle")).unwrap();
    for file in [
        "Sources/Host.swift",
        "Bridge.h",
        "AppIcon.png",
        "Assets/AccentColor.colorset/Contents.json",
    ] {
        fs::write(ios.join(file), "").unwrap();
    }
    fs::write(rune.join("assets/fonts/Font.ttf"), "").unwrap();
    fs::write(rune.join("ios/Settings.bundle/Root.plist"), "").unwrap();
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
    let phone = host.command(|c| holds(c, "tools/src/blood/phone.ts"));
    assert!(holds(&phone, "ios-sim-arm64"));
    assert_eq!(phone.last().unwrap(), "phone");
    assert!(holds(
        &swift,
        &out.join("phone/libBloodPhone.a").display().to_string()
    ));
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
