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
fn attach_menu_from_more_opens_clear_of_the_returning_keyboard() {
    if !darwin() {
        return;
    }
    let source = read(&sources().join("HandSurfaceOrders.swift"));
    let place = member(&source, "var attachFrom: CGRect");
    let check = include_str!("swift/attach_place.swift").replace("ATTACH_FROM", &place);
    let (_dir, root) = temporary();
    execute(
        &[&main_swift(&root, &check)],
        Some(&apple_environment().unwrap()),
        30,
    );
}

#[test]
fn hangul_syllables_keep_their_final_consonant() {
    if !darwin() {
        return;
    }
    let (_dir, root) = temporary();
    let main = main_swift(&root, include_str!("swift/typed_hangul.swift"));
    execute(
        &[&sources().join("TypedHangul.swift"), &main],
        Some(&apple_environment().unwrap()),
        30,
    );
}

#[test]
fn chords_of_a_layout_without_latin_letters_go_by_place() {
    if !darwin() {
        return;
    }
    let (_dir, root) = temporary();
    let main = main_swift(&root, include_str!("swift/key_place.swift"));
    execute(
        &[&sources().join("KeyPlace.swift"), &main],
        Some(&apple_environment().unwrap()),
        30,
    );
}
