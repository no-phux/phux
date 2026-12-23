//! The Swift-executing tests: each compiles shipped ios/Sources code with
//! inert adapters for the macOS host and runs it; skipped off macOS.

use std::fs;
use std::path::{Path, PathBuf};

use super::temporary;
use crate::ios::build::run::{Env, apple_environment, capture, cmd};
use crate::paths;

fn sources() -> PathBuf {
    paths::ios().join("Sources")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn darwin() -> bool {
    cfg!(target_os = "macos") || {
        eprintln!("skipped: Swift execution needs Xcode");
        false
    }
}

/// Compile `files` and run the binary; the compiler and binary run in
/// `env`, or this process's. Pass [`apple_environment`]: a Nix shell's
/// `SDKROOT` and `DEVELOPER_DIR` name an SDK with no Swift library.
fn execute(files: &[&Path], env: Option<&Env>, timeout: u64) {
    let (_dir, root) = temporary();
    let binary = root.join("check");
    let mut swiftc = cmd(
        "/usr/bin/xcrun --sdk macosx swiftc -swift-version 6 -warnings-as-errors",
        &[],
    );
    swiftc.extend(files.iter().map(|file| file.display().to_string()));
    swiftc.extend(cmd("-o {}", &[&binary]));
    capture(&swiftc, env, 120).unwrap();
    capture(&[binary.display().to_string()], env, timeout).unwrap();
}

fn main_swift(root: &Path, source: &str) -> PathBuf {
    let main = root.join("main.swift");
    fs::write(&main, source).unwrap();
    main
}

/// Keep the shipped method body, including its nested control flow.
fn member(source: &str, signature: &str) -> String {
    let start = source.find(signature).expect(signature);
    let end = source[start..].find("\n    }").expect("a member end") + start + "\n    }".len();
    source[start..end].to_owned()
}

fn members(source: &str, signatures: &[&str]) -> String {
    signatures
        .iter()
        .map(|signature| member(source, signature))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One shipped top-level declaration, signature through its closing brace.
fn block(source: &str, signature: &str) -> String {
    let start = source.find(signature).expect(signature);
    let mut depth = 0usize;
    for (offset, ch) in source[start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return source[start..=start + offset].to_owned();
                }
            }
            _ => {}
        }
    }
    panic!("unterminated {signature}");
}

/// One shipped declaration line, so its exact parameter labels are compiled.
fn declaration(source: &str, needle: &str) -> String {
    source
        .lines()
        .find(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle}"))
        .trim()
        .to_owned()
}

#[test]
fn pasted_images_obey_the_file_admission_limit() {
    if !darwin() {
        return;
    }
    let source = read(&sources().join("Attachments.swift"));
    let methods = members(
        &source,
        &[
            "static func pasted()",
            "nonisolated static func file(_ data:",
        ],
    );
    let limit = source
        .lines()
        .find(|line| line.contains("static let maximumBytes ="))
        .unwrap();
    let file_type = member(&source, "struct File:");
    let (head, tail) = (
        include_str!("swift/admission_pasted_head.swift"),
        include_str!("swift/admission_pasted_tail.swift"),
    );
    let (_dir, root) = temporary();
    execute(
        &[&main_swift(
            &root,
            &format!("{head}{limit}\n{file_type}\n{methods}{tail}"),
        )],
        Some(&apple_environment().unwrap()),
        30,
    );
}

#[test]
fn failed_saved_host_read_preserves_the_current_computer() {
    if !darwin() {
        return;
    }
    let source = read(&sources().join("ConnectionForm.swift"));
    let mut methods = members(
        &source,
        &[
            "static var computers:",
            "static func select(",
            "static func load()",
        ],
    );
    if source.contains("private static func load(_") {
        methods = [methods, member(&source, "private static func load(_")].join("\n");
    }
    // In-memory defaults and a fake Security API ensure these tests never
    // touch the user's saved hosts, Keychain, credentials or device.
    let methods = methods.replace("UserDefaults.standard", "defaults");
    let (head, tail) = (
        include_str!("swift/admission_hosts_head.swift"),
        include_str!("swift/admission_hosts_tail.swift"),
    );
    let (_dir, root) = temporary();
    execute(
        &[&main_swift(&root, &format!("{head}{methods}{tail}"))],
        Some(&apple_environment().unwrap()),
        30,
    );
}

#[test]
fn shipped_callbacks_preserve_request_identity_and_lifecycle() {
    if !darwin() {
        return;
    }
    let request = read(&sources().join("HeldMenuRequest.swift"));
    let menu = read(&sources().join("HeldMenu.swift")).replace("import UIKit", "");
    let (adapters, checks) = (
        include_str!("swift/held_menu_adapters.swift"),
        include_str!("swift/held_menu_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(&root, &format!("{adapters}{request}{menu}{checks}"));
    execute(&[&main], Some(&apple_environment().unwrap()), 10);
}

#[test]
fn composer_delivery_diagnostics_are_strict_and_change_sensitive() {
    if !darwin() {
        return;
    }
    let (_dir, root) = temporary();
    let main = main_swift(
        &root,
        &read(&paths::ios().join("Tests/ComposerDelivery.swift")),
    );
    let evidence = sources().join("QualificationEvidence.swift");
    execute(&[&evidence, &main], Some(&apple_environment().unwrap()), 10);
}

#[test]
fn input_returns_before_a_coalesced_frame() {
    if !darwin() {
        return;
    }
    let view = read(&sources().join("RuneView.swift"));
    let methods = members(&view, &["private func send(", "func runtimeWake()"]);
    let checks = include_str!("swift/input_wake.swift").replace("// VIEW METHODS", &methods);
    let (_dir, root) = temporary();
    let main = main_swift(&root, &checks);
    let cadence = sources().join("FrameCadence.swift");
    execute(&[&cadence, &main], Some(&apple_environment().unwrap()), 10);
}

#[test]
fn failed_drawables_and_unpresented_evidence_never_claim_success() {
    if !darwin() {
        return;
    }
    let (_dir, root) = temporary();
    let main = main_swift(&root, include_str!("swift/frame_cadence_main.swift"));
    let (cadence, evidence) = (
        sources().join("FrameCadence.swift"),
        sources().join("QualificationEvidence.swift"),
    );
    execute(
        &[&cadence, &evidence, &main],
        Some(&apple_environment().unwrap()),
        10,
    );
}

#[test]
fn opencode_launch_callback_forwards_receipts_and_errors() {
    if !darwin() {
        return;
    }
    let journey = read(&sources().join("QualificationOpenCode.swift"));
    let launch = read(&sources().join("QualificationOpenCodeLaunch.swift"));
    let journey_contract = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}",
        declaration(&journey, "private let agent:"),
        declaration(&journey, "private let prompt:"),
        declaration(&journey, "private let questionPrompt:"),
        declaration(&journey, "private let write:"),
        declaration(&journey, "private static let stopPrompt ="),
        member(&journey, "init(agent:"),
        declaration(&journey, "private var diagnostics ="),
    );
    let launch_contract = format!(
        "{}\n{}\n{}\n{}\n{}",
        declaration(&launch, "private let original:"),
        declaration(&launch, "private let echo:"),
        declaration(&launch, "private let directTexts:"),
        declaration(&launch, "private let write:"),
        member(&launch, "init(original:"),
    );
    let callback = member(&journey, "private lazy var launchJourney");
    let shim = format!(
        "import Foundation\n\n@MainActor final class QualificationOpenCode {{\n\
         {journey_contract}\n{callback}\n}}\n\n\
         @MainActor final class QualificationOpenCodeLaunch {{\n\
         {launch_contract}\n}}\n\n"
    );
    let checks = include_str!("swift/opencode_launch_callback_checks.swift");
    let (_dir, root) = temporary();
    let main = main_swift(&root, &format!("{shim}{checks}"));
    execute(
        &[
            &main,
            &sources().join("QualificationEvidence.swift"),
            &sources().join("QualificationOpenCodeDraft.swift"),
        ],
        Some(&apple_environment().unwrap()),
        10,
    );
}

#[test]
fn opencode_never_types_over_a_foreign_or_unconfirmed_draft() {
    if !darwin() {
        return;
    }
    let (_dir, root) = temporary();
    let main = main_swift(&root, include_str!("swift/opencode_draft_checks.swift"));
    execute(
        &[&main, &sources().join("QualificationOpenCodeDraft.swift")],
        Some(&apple_environment().unwrap()),
        20,
    );
}

#[test]
fn opencode_first_send_warning_survives_later_records() {
    if !darwin() {
        return;
    }
    let source = read(&sources().join("QualificationOpenCode.swift"));
    let methods = members(
        &source,
        &[
            "private func record(_ stage: Step)",
            "private func recordFirstSendWarning(_ surface: RuneView)",
            "private static func wallMilliseconds",
        ],
    );
    let (head, checks) = (
        include_str!("swift/opencode_draft_stage_head.swift"),
        include_str!("swift/opencode_draft_stage_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(
        &root,
        &format!("{head}extension QualificationOpenCode {{\n{methods}\n}}\n{checks}"),
    );
    execute(
        &[&main, &sources().join("QualificationOpenCodeDraft.swift")],
        Some(&apple_environment().unwrap()),
        10,
    );
}

#[test]
fn opencode_actor_binds_each_draft_and_send_to_the_original_timeline() {
    if !darwin() {
        return;
    }
    let actor = read(&sources().join("QualificationOpenCode.swift"))
        .replace("import UIKit", "import Foundation");
    let (head, checks) = (
        include_str!("swift/opencode_draft_actor_head.swift"),
        include_str!("swift/opencode_draft_actor_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(&root, &format!("{head}{actor}{checks}"));
    execute(
        &[&main, &sources().join("QualificationOpenCodeDraft.swift")],
        Some(&apple_environment().unwrap()),
        20,
    );
}

#[test]
fn opencode_probe_honors_one_terminal_guard_failure() {
    if !darwin() {
        return;
    }
    let probe = read(&sources().join("QualificationProbe.swift"));
    let actor = read(&sources().join("QualificationOpenCode.swift"))
        .replace("import UIKit", "import Foundation");
    let progress = block(
        &read(&sources().join("QualificationEvidence.swift")),
        "struct QualificationProgress {",
    );
    let methods = members(
        &probe,
        &[
            "func failure(_ message: String)",
            "private func observeOpenCodeJourney(input: RuneInput)",
        ],
    );
    let (head, dispatch, actor_checks, checks) = (
        include_str!("swift/opencode_draft_actor_head.swift"),
        include_str!("swift/opencode_draft_dispatch_head.swift"),
        include_str!("swift/opencode_draft_actor_checks.swift"),
        include_str!("swift/opencode_draft_dispatch_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(
        &root,
        &format!("{head}{actor}{dispatch}{progress}\n{methods}\n}}\n{actor_checks}{checks}"),
    );
    execute(
        &[&main, &sources().join("QualificationOpenCodeDraft.swift")],
        Some(&apple_environment().unwrap()),
        20,
    );
}

#[test]
fn opencode_pending_draft_guard_stays_exact() {
    if !darwin() {
        return;
    }
    let source = read(&sources().join("QualificationOpenCode.swift"));
    let contract = format!(
        "{}\n{}\n}}\n",
        declaration(&source, "private static let fieldLabel ="),
        member(&source, "private func draftReady"),
    );
    let (head, checks) = (
        include_str!("swift/opencode_draft_ready_head.swift"),
        include_str!("swift/opencode_draft_ready_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(&root, &format!("{head}{contract}{checks}"));
    execute(&[&main], Some(&apple_environment().unwrap()), 10);
}

/// The shipped reader keeps visible live regions as stops and withholds
/// only Rune's synthetic window announcer, so a phone's launch status,
/// compose warning and alert reach a reader instead of vanishing.
#[test]
fn reader_keeps_visible_live_regions_and_withholds_only_the_announcer() {
    if !darwin() {
        return;
    }
    let tree = read(&sources().join("RuneAccessibilityTree.swift")).replace("import UIKit", "");
    let (head, checks) = (
        include_str!("swift/reader_live_regions_head.swift"),
        include_str!("swift/reader_live_regions_checks.swift"),
    );
    let (_dir, root) = temporary();
    let main = main_swift(&root, &format!("{head}{tree}{checks}"));
    execute(&[&main], Some(&apple_environment().unwrap()), 10);
}

#[test]
fn native_probe_tree_picks_only_the_current_visible_pane() {
    if !darwin() {
        return;
    }
    let tree = sources().join("QualificationOpenCodeTree.swift");
    let (_dir, root) = temporary();
    let main = main_swift(&root, include_str!("swift/opencode_tree_checks.swift"));
    execute(&[&tree, &main], Some(&apple_environment().unwrap()), 30);
}
