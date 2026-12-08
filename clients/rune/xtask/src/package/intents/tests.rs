use super::*;
use crate::process::{Output, RunError};

/// Answers Apple's tools as a Mac with Xcode would; the metadata
/// processor writes `listed` into its output.
struct Scripted {
    calls: Vec<Cmd>,
    listed: Option<String>,
}

impl Runner for Scripted {
    fn run(&mut self, cmd: &Cmd) -> Result<Output, RunError> {
        self.calls.push(cmd.clone());
        let argv: Vec<&str> = cmd.argv.iter().map(String::as_str).collect();
        let out = match argv[..] {
            [_, "--sdk", "macosx", "--show-sdk-path"] => "/sdk\n",
            [_, "--sdk", "macosx", "--find", "swiftc"] => "/tc/usr/bin/swiftc\n",
            ["/usr/bin/xcodebuild", "-version"] => "Xcode 27.0\nBuild version 27A1\n",
            [_, "appintentsmetadataprocessor", "--output", output, ..] => {
                if let Some(listed) = &self.listed {
                    let dir = Path::new(output).join("Metadata.appintents");
                    std::fs::create_dir_all(&dir).map_err(|e| RunError::Spawn(e.to_string()))?;
                    std::fs::write(dir.join("extract.actionsdata"), listed)
                        .map_err(|e| RunError::Spawn(e.to_string()))?;
                }
                ""
            }
            _ => "",
        };
        Ok(Output::ok(out))
    }
}

fn after<'a>(cmd: &'a Cmd, flag: &str) -> &'a str {
    let at = cmd
        .argv
        .iter()
        .position(|a| a == flag)
        .unwrap_or_else(|| unreachable!("{flag}"));
    &cmd.argv[at + 1]
}

fn build(listed: Option<&str>) -> (Scripted, Result<()>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let mut runner = Scripted {
        calls: Vec::new(),
        listed: listed.map(str::to_owned),
    };
    let rune = crate::paths::rune();
    let result = compile(&mut runner, &rune, &dir.path().join("intents")).and_then(|intents| {
        let resources = dir.path().join("Resources");
        metadata(
            &mut runner,
            &intents,
            &dir.path().join("phux-rune"),
            &resources,
        )
    });
    (runner, result, dir)
}

/// The package's macOS step compiles the actions for the app's floor and
/// runs the metadata processor for macOS on the linked executable, with
/// Apple's toolchain rather than a Nix shell's SDK.
#[test]
fn the_mac_actions_compile_and_get_their_metadata() {
    let listed = ACTIONS.join(" ");
    let (runner, result, dir) = build(Some(&listed));
    assert!(result.is_ok(), "{result:?}");
    let swiftc = runner
        .calls
        .iter()
        .find(|c| c.argv.contains(&"-target".to_owned()));
    let swiftc = swiftc.unwrap_or_else(|| unreachable!("swiftc"));
    assert_eq!(after(swiftc, "-target"), "arm64-apple-macos14.0");
    assert!(after(swiftc, "-emit-const-values-path").ends_with(".swiftconstvalues"));
    assert!(
        swiftc
            .argv
            .iter()
            .any(|a| a.ends_with("macos/Intents/PhuxIntents.swift"))
    );
    let processor = runner.calls.last().unwrap_or_else(|| unreachable!("calls"));
    assert_eq!(processor.argv[1], "appintentsmetadataprocessor");
    assert_eq!(after(processor, "--platform-family"), "macOS");
    assert_eq!(after(processor, "--deployment-target"), MIN_MACOS);
    assert_eq!(after(processor, "--toolchain-dir"), "/tc");
    assert_eq!(after(processor, "--xcode-version"), "27.0");
    assert_eq!(
        Path::new(after(processor, "--binary-file")),
        dir.path().join("phux-rune")
    );
    for call in &runner.calls {
        assert!(call.clear_env, "{:?}", call.argv);
        assert!(
            call.env
                .iter()
                .all(|(k, _)| k != "SDKROOT" && k != "DEVELOPER_DIR")
        );
    }
}

/// No metadata, or metadata missing an action, fails the package.
#[test]
fn missing_metadata_or_a_missing_action_fails() {
    let (_, result, _dir) = build(None);
    assert!(
        format!("{result:?}").contains("was not written"),
        "{result:?}"
    );
    let (_, result, _dir) = build(Some("RunCommandIntent NewSessionIntent"));
    assert!(
        format!("{result:?}").contains("ShowSessionIntent"),
        "{result:?}"
    );
}

#[test]
fn the_link_adds_the_object_and_the_swift_runtime() {
    let intents = Intents {
        object: PathBuf::from("/out/PhuxIntents.o"),
        source: PathBuf::new(),
        consts: PathBuf::new(),
        sdk: "/sdk".to_owned(),
        toolchain: PathBuf::from("/tc"),
        out: PathBuf::new(),
    };
    let args = link_args(&intents);
    assert_eq!(
        args,
        [
            "-C",
            "link-arg=/out/PhuxIntents.o",
            "-C",
            "link-arg=-L/sdk/usr/lib/swift",
            "-C",
            "link-arg=-L/tc/usr/lib/swift/macosx",
            "-C",
            "link-arg=-Wl,-rpath,/usr/lib/swift",
            "-C",
            "link-arg=-F/sdk/System/Library/Frameworks",
        ]
    );
}

/// The actions' floor is the app's.
#[test]
fn the_actions_target_the_apps_minimum_macos() {
    let plist = std::fs::read_to_string(crate::paths::rune().join("packaging/Info.plist"));
    let plist = plist.unwrap_or_default();
    let floor = format!("<key>LSMinimumSystemVersion</key>\n\t<string>{MIN_MACOS}</string>");
    assert!(plist.contains(&floor));
    assert!(TARGET.ends_with(MIN_MACOS));
}

/// Each action the metadata must list is one the Swift file declares.
#[test]
fn the_swift_file_declares_each_action() {
    let swift =
        std::fs::read_to_string(crate::paths::rune().join("macos/Intents/PhuxIntents.swift"));
    let swift = swift.unwrap_or_default();
    for action in ACTIONS {
        assert!(
            swift.contains(&format!("struct {action}: AppIntent")),
            "{action}"
        );
    }
    let bridge = crate::paths::rune().join("src/features/opened/scripting/intents.rs");
    let bridge = std::fs::read_to_string(bridge).unwrap_or_default();
    for entry in [
        "phux_intent_run",
        "phux_intent_new_session",
        "phux_intent_show",
    ] {
        assert!(
            swift.contains(&format!("@_silgen_name(\"{entry}\")")),
            "{entry}"
        );
        assert!(
            bridge.contains(&format!("extern \"C\" fn {entry}(")),
            "{entry}"
        );
    }
}

/// The executable that links the actions is built for the app's floor, so
/// the Swift concurrency runtime comes from the OS rather than `@rpath`.
#[test]
fn the_linking_build_targets_the_apps_floor() {
    let intents = Intents {
        object: PathBuf::from("/out/PhuxIntents.o"),
        source: PathBuf::new(),
        consts: PathBuf::new(),
        sdk: "/sdk".to_owned(),
        toolchain: PathBuf::from("/tc"),
        out: PathBuf::new(),
    };
    let mut build = Cmd::new(&["cargo", "rustc", "--bin", "phux-rune"]);
    super::super::cargo_link(&mut build, &intents);
    assert_eq!(build.env_value("MACOSX_DEPLOYMENT_TARGET"), Some(MIN_MACOS));
    assert_eq!(build.argv[4], "--");
    assert_eq!(build.argv[5..], link_args(&intents)[..]);
}
