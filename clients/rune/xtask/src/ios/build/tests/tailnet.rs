//! The pinned, isolated iOS tailnet build, headless.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Fake, holds, temporary};
use crate::ios::build::license_sources::render;
use crate::ios::build::run::{Env, sha256, walk};
use crate::ios::build::tailnet::{
    ARTIFACT_SHA256, ARTIFACT_URL, Inventory, TAILSCALE_REVISION, artifact, framework_slice,
    isolated, swift_build, tailscale_notices, verify_archive,
};
use crate::paths;

fn package() -> PathBuf {
    paths::ios().join("Tailnet")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn inventory() -> Inventory {
    serde_json::from_str(&read(&package().join("license-sources.json"))).unwrap()
}

fn offline() -> Fake {
    Fake::new(|_| Ok(String::new()))
}

#[derive(serde::Deserialize)]
struct Resolved {
    pins: Vec<Pin>,
}

#[derive(serde::Deserialize)]
struct Pin {
    identity: String,
    state: serde_json::Value,
}

fn pins() -> Vec<Pin> {
    serde_json::from_str::<Resolved>(&read(&package().join("Package.resolved")))
        .unwrap()
        .pins
}

#[test]
fn manifest_and_lock_pin_exact_dependency_closure() {
    let manifest = read(&package().join("Package.swift"));
    assert!(manifest.contains(ARTIFACT_SHA256));
    assert!(manifest.contains("exact: \"2.104.0\"") && manifest.contains("exact: \"0.15.0\""));
    let pins = pins();
    let mut identities: Vec<&str> = pins.iter().map(|pin| pin.identity.as_str()).collect();
    identities.sort_unstable();
    identities.dedup();
    let expected = [
        "swift-asn1",
        "swift-atomics",
        "swift-collections",
        "swift-crypto",
        "swift-nio",
        "swift-nio-ssh",
        "swift-system",
    ];
    assert_eq!(identities, expected);
    assert!(
        pins.iter()
            .all(|pin| pin.state["revision"].as_str().unwrap().len() == 40)
    );
}

#[test]
fn warnings_are_errors_for_each_first_party_target_in_all_configurations() {
    let manifest = read(&package().join("Package.swift"));
    for (kind, name) in [
        ("target", "RuneTailnet"),
        ("testTarget", "RuneTailnetTests"),
    ] {
        let target = manifest
            .split_once(&format!(".{kind}(name: \"{name}\","))
            .unwrap()
            .1;
        let target = target.split_once("\n        .").map_or(target, |(t, _)| t);
        assert!(
            target.contains("swiftSettings: [.unsafeFlags([\"-warnings-as-errors\"])]"),
            "{name}"
        );
        assert!(
            !target.contains(".when(") && !target.contains("-suppress-warnings"),
            "{name}"
        );
    }
    assert_eq!(manifest.matches("\"-warnings-as-errors\"").count(), 2);
}

#[test]
fn ci_host_tests_do_not_forward_warning_flags_to_dependencies() {
    let workflow = read(&paths::repo().join(".github/workflows/rune-build.yml"));
    let step = workflow
        .split_once("- name: Test native tailnet trust, SSH and cancellation")
        .unwrap()
        .1;
    let step = step.split_once("\n      - ").map_or(step, |(s, _)| s);
    assert!(step.contains("swift test"));
    assert!(!step.contains("-warnings-as-errors") && !step.contains("-Xswiftc"));
}

#[test]
fn artifact_digest_is_checked_before_extracting() {
    let (_dir, out) = temporary();
    fs::write(
        out.join("TailscaleKit.xcframework.zip"),
        b"not the artifact",
    )
    .unwrap();
    let mut host = offline();
    let error = artifact(&mut host, &out, &Env::new()).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"));
    assert!(host.calls.is_empty() && !out.join("artifact").exists());
}

#[test]
fn checked_digest_is_required_for_supplied_offline_archive() {
    let (_dir, out) = temporary();
    let source = out.join("untrusted.zip");
    fs::write(&source, b"untrusted").unwrap();
    let mut host = offline();
    let env = Env::from([(
        "RUNE_TAILSCALE_ARCHIVE".into(),
        source.display().to_string(),
    )]);
    let error = artifact(&mut host, &out, &env).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"));
    assert_eq!(host.fetches, 0);
    assert!(!out.join("TailscaleKit.xcframework.zip").exists());
}

#[test]
fn archive_cannot_escape_output_directory() {
    let (_dir, root) = temporary();
    let path = root.join("unsafe.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    writer
        .start_file("../outside", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"bad").unwrap();
    writer.finish().unwrap();
    let error = verify_archive(&path, &sha256(&fs::read(&path).unwrap())).unwrap_err();
    assert!(error.to_string().contains("unsafe"));
}

#[test]
fn framework_slice_is_platform_specific() {
    let (_dir, root) = temporary();
    let mut libraries = Vec::new();
    for (variant, identifier) in [
        (None, "ios-arm64"),
        (Some("simulator"), "ios-arm64-simulator"),
    ] {
        fs::create_dir_all(root.join(identifier).join("TailscaleKit.framework")).unwrap();
        let mut item = json!({"SupportedPlatform": "ios", "SupportedArchitectures": ["arm64"],
                              "LibraryIdentifier": identifier, "LibraryPath": "TailscaleKit.framework"});
        if let Some(variant) = variant {
            item["SupportedPlatformVariant"] = json!(variant);
        }
        libraries.push(item);
    }
    plist::to_file_xml(
        root.join("Info.plist"),
        &json!({"AvailableLibraries": libraries}),
    )
    .unwrap();
    let parent = |sim| {
        framework_slice(&root, sim)
            .unwrap()
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_owned()
    };
    assert_eq!(parent(false), "ios-arm64");
    assert_eq!(parent(true), "ios-arm64-simulator");
}

/// What a `SwiftPM` build leaves under `out`: its products, pinned
/// checkouts with their licenses, and the C shim module maps.
fn built_tree(out: &Path) -> PathBuf {
    let products = out.join("products");
    fs::create_dir_all(products.join("Modules/RuneTailnet.swiftmodule")).unwrap();
    fs::write(products.join("libRuneTailnet.a"), b"").unwrap();
    fs::create_dir(products.join("swift_nio_NIOPosix.bundle")).unwrap();
    let checkouts = out.join("build/checkouts");
    for pin in pins() {
        fs::create_dir_all(checkouts.join(&pin.identity)).unwrap();
        fs::write(
            checkouts.join(&pin.identity).join("LICENSE.txt"),
            pin.identity,
        )
        .unwrap();
    }
    for shim in [
        "swift-atomics/Sources/_AtomicsShims",
        "swift-nio/Sources/CNIOWindows",
    ] {
        fs::create_dir_all(checkouts.join(shim).join("include")).unwrap();
        fs::write(checkouts.join(shim).join("include/module.modulemap"), "").unwrap();
    }
    products
}

#[test]
fn prepare_integration_contract_and_isolation() {
    let (_dir, out) = temporary();
    let out = out.canonicalize().unwrap();
    let products = built_tree(&out);
    let framework = out.join("artifact/ios-arm64/TailscaleKit.framework");
    fs::create_dir_all(&framework).unwrap();
    let (root, listing) = (out.display().to_string(), products.display().to_string());
    let mut host = Fake::new(move |call| {
        let env = &call.env;
        assert!(!env.keys().any(|key| key.starts_with("PHUX_")));
        assert!(!env.contains_key("SDKROOT")); // SwiftPM manifests use the host SDK.
        assert!(env["CLANG_MODULE_CACHE_PATH"].starts_with(&root));
        Ok(if call.name == "products" {
            listing.clone()
        } else {
            "/SDK\n".into()
        })
    });
    let mut env: Env = std::env::vars().collect();
    env.insert("PHUX_SOCKET".into(), "production".into());
    env.insert("SDKROOT".into(), "/inherited-ios-sdk".into());
    let env = isolated(&env, &out);
    let xcframework = out.join("artifact");
    let result = swift_build(
        &mut host,
        &out,
        &env,
        [&xcframework, &framework],
        "tailscale notices",
        (false, false),
    )
    .unwrap();
    assert_eq!(result.frameworks, [framework]);
    assert!(
        result
            .resources
            .contains(&products.join("swift_nio_NIOPosix.bundle"))
    );
    assert!(
        result
            .resources
            .contains(&out.join("package/PrivacyInfo.xcprivacy"))
    );
    assert!(holds(
        &result.swift_flags,
        &products.join("libRuneTailnet.a").display().to_string()
    ));
    assert!(holds(&result.swift_flags, "@executable_path/Frameworks"));
    assert!(
        result.notices.contains("swift-nio-ssh") && result.notices.ends_with("tailscale notices")
    );
    let build = host.command(|c| holds(c, "--product"));
    assert_eq!(
        build[..5],
        ["/usr/bin/xcrun", "--sdk", "macosx", "swift", "build"]
    );
    for flag in [
        "--force-resolved-versions",
        "--disable-keychain",
        "arm64-apple-ios26.0",
        "/SDK",
    ] {
        assert!(holds(&build, flag), "{flag}");
    }
    assert!(!holds(&build, "-warnings-as-errors") && !holds(&build, "-Xswiftc"));
    assert!(holds(&build, &out.join("build").display().to_string()));
    let copied = read(&out.join("package/Package.swift"));
    assert!(copied.contains("path: \"../artifact\"") && !copied.contains(ARTIFACT_URL));
    assert_eq!(
        copied
            .matches("swiftSettings: [.unsafeFlags([\"-warnings-as-errors\"])]")
            .count(),
        2
    );
    assert!(out.join("integration.json").is_file());
}

#[test]
fn license_manifest_pins_actual_artifact_closure() {
    let inventory = inventory();
    assert_eq!(
        (
            inventory.artifact_revision.as_str(),
            inventory.go_version.as_str()
        ),
        (TAILSCALE_REVISION, "1.27.2")
    );
    assert_eq!(inventory.modules.len(), 30);
    for name in [
        "libtailscale",
        "tailscale.com",
        "go",
        "github.com/tailscale/wireguard-go",
        "golang.org/x/sys",
    ] {
        assert!(inventory.modules.iter().any(|m| m.name == name), "{name}");
    }
    assert!(inventory.modules.iter().all(|m| m.text_sha256.len() == 64));
    for path in walk(&package())
        .unwrap()
        .iter()
        .filter(|path| path.is_file())
    {
        assert!(
            fs::metadata(path).unwrap().len() < 20_000,
            "{}",
            path.display()
        );
    }
    // `license-sources` writes the committed manifest byte for byte.
    assert_eq!(
        render(&inventory).unwrap(),
        read(&package().join("license-sources.json"))
    );
}

#[test]
fn untrusted_license_text_is_not_published_or_cached() {
    let (_dir, out) = temporary();
    let mut host = offline();
    host.fetched = Some(b"untrusted text".to_vec());
    let error = tailscale_notices(&mut host, &package(), &out).unwrap_err();
    assert!(error.to_string().contains("license checksum mismatch"));
    assert_eq!(fs::read_dir(out.join("licenses")).unwrap().count(), 0);
}

#[test]
fn cached_license_is_reverified_before_reuse_without_network() {
    let first = inventory().modules[0].text_sha256.clone();
    let (_dir, out) = temporary();
    fs::create_dir(out.join("licenses")).unwrap();
    fs::write(out.join("licenses").join(format!("{first}.txt")), "altered").unwrap();
    let mut host = offline();
    let error = tailscale_notices(&mut host, &package(), &out).unwrap_err();
    assert!(error.to_string().contains("license checksum mismatch"));
    assert_eq!(host.fetches, 0);
}
