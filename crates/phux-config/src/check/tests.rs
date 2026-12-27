use std::path::Path;

use super::*;

const PATH: &str = "/nonexistent/config.toml";

fn run(input: &str) -> CheckReport {
    check(input, Path::new(PATH)).expect("check runs")
}

fn paths(report: &CheckReport) -> Vec<&str> {
    report.findings.iter().map(|f| f.path.as_str()).collect()
}

/// Configs that must check clean: the shipped defaults (otherwise every
/// user's check reports a phux bug as their typo) and valid use of each
/// free-form surface.
#[test]
fn valid_configs_check_clean() {
    let max_history = crate::MAX_HISTORY_BYTES;
    let floor = phux_protocol::wire::frame::MAX_AGENT_SESSION_RECORD_BYTES;
    for input in [
        String::new(),
        "[keybindings]\nwhich-key = false\n\n[sidebar]\nenabled = true\n".to_owned(),
        format!("[defaults]\nhistory-bytes = {max_history}\n"),
        "[defaults]\nhistory-bytes = 1\n".to_owned(),
        format!("[limits]\nmetadata-value-bytes = {floor}\n"),
        "[[hooks.after-new-pane]]\nwhen = { session-startswith = \"work\" }\naction = \"noop\"\n".to_owned(),
        "[keybindings]\nprefix = \"C-b\"\n\n[keybindings.global]\n\"M-Enter\" = \"detach\"\n\n[keybindings.prefix-table]\nw = \"tab-picker\"\n".to_owned(),
        // A user key mode, entered once from the prefix table.
        "[keybindings.modes.pick]\ny = \"copy-mode\"\nq = \"exit-mode\"\n\n\
         [keybindings.mode-options.pick]\nexclusive = false\n\n\
         [keybindings.prefix-table]\nr = { action = \"enter-mode\", name = \"pick\", once = true }\n".to_owned(),
        // Parameterized-action arguments are the dispatcher's business.
        "[keybindings.prefix-table]\nR = { action = \"resize-pane\", direction = \"left\", amount = 3, made-up-arg = true }\n".to_owned(),
        "[[hooks.pane-exit]]\nwhen = { exit-code = 0 }\naction = \"noop\"\n\n\
         [[hooks.pane-exit]]\nwhen = { exit-code = \"*\" }\naction = { kind = \"run\", command = \"say done\" }\n\n\
         [[hooks.agent-state-changed]]\nwhen = { to = \"blocked\" }\naction = { kind = \"run\", command = [\"afplay\", \"/tmp/x.aiff\"] }\n".to_owned(),
        "[status]\nleft = [{ kind = \"windows\", separator = \" | \" }]\n\
         center = [\"help-hints\"]\n\
         right = [{ kind = \"session-name\", format = \"[{name}]\", style = { fg = \"red\", bold = true } }, { kind = \"time\", format = \" %H:%M\" }]\n".to_owned(),
        // Every colour syntax the renderer reads.
        "[theme]\naccent = \"#1e66f5\"\n\
         chord = \"light-green\"\ndim = \"244\"\nsurface = \"reset\"\npane_title_focus = \"Bright Cyan\"\n".to_owned(),
    ] {
        let report = run(&input);
        assert!(report.is_ok(), "false positives for {input:?}: {:?}", report.findings);
    }
}

/// A selected theme that loads checks clean, as `config reload` accepts it.
#[test]
fn a_loadable_theme_file_checks_clean() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("colors.toml");
    let palette = (0..16)
        .map(|n| format!("color{n} = \"#808080\"\n"))
        .collect::<Vec<_>>()
        .concat();
    std::fs::write(&file, palette).expect("write");
    let report = run(&format!(
        "[theme]\nfile = {:?}\n",
        file.display().to_string()
    ));
    assert!(report.is_ok(), "{:?}", report.findings);
}

/// Each fault class: located at its full path, classified, and carrying
/// the fix-oriented text (suggestion, maximum, valid keys).
#[test]
#[allow(clippy::too_many_lines, reason = "one case table")]
fn each_mistake_is_located_classified_and_explained() {
    let floor = phux_protocol::wire::frame::MAX_AGENT_SESSION_RECORD_BYTES.to_string();
    let cases: &[(&str, &str, Fault, &[&str])] = &[
        (
            "[sidebar]\nenabledd = true\n",
            "sidebar.enabledd",
            Fault::UnknownKey,
            &["expected one of"],
        ),
        (
            "[keybindings]\nwhich-key = \"yes\"\n",
            "keybindings.which-key",
            Fault::BadValue,
            &[],
        ),
        (
            "[defaults]\nhistory-bytes = 134217728\n",
            "defaults.history-bytes",
            Fault::BadValue,
            &["67108864"],
        ),
        (
            "[limits]\nmetadata-value-bytes = 0\n",
            "limits.metadata-value-bytes",
            Fault::BadValue,
            &[&floor],
        ),
        (
            "[keybindings.prefix-table]\nq = \"kill-pain\"\n",
            "keybindings.prefix-table.q",
            Fault::UnknownName,
            &["unknown action `kill-pain` (did you mean `kill-pane`?)"],
        ),
        (
            "[keybindings.prefix-table]\n\"q-\" = \"kill-pane\"\n",
            "keybindings.prefix-table.q-",
            Fault::BadChord,
            &[],
        ),
        (
            "[keybindings]\nprefix = \"Ctrl-a\"\n",
            "keybindings.prefix",
            Fault::BadChord,
            &[],
        ),
        (
            "[keybindings.prefix-table]\nR = { action = \"resize-pain\", direction = \"left\" }\n",
            "keybindings.prefix-table.R",
            Fault::UnknownName,
            &["`resize-pane`"],
        ),
        (
            "[keybindings.prefix-table]\n\"y\" = \"copy-mode\"\n\"y x\" = \"kill-pane\"\n",
            "keybindings.prefix-table.\"y x\"",
            Fault::BadChord,
            &["ambiguous prefix"],
        ),
        // Key modes: an enter-mode naming no mode, or no mode at all; a bad
        // binding inside a mode; options for a mode that does not exist; a
        // mode name the resolver refuses; ambiguity inside a mode.
        (
            "[keybindings.prefix-table]\nr = { action = \"enter-mode\", name = \"resise\" }\n",
            "keybindings.prefix-table.r",
            Fault::UnknownName,
            &["unknown key mode `resise` (did you mean `resize`?)"],
        ),
        (
            "[keybindings.prefix-table]\nr = \"enter-mode\"\n",
            "keybindings.prefix-table.r",
            Fault::BadValue,
            &["enter-mode needs a mode"],
        ),
        (
            "[keybindings.modes.resize]\nx = \"kill-pain\"\n",
            "keybindings.modes.resize.x",
            Fault::UnknownName,
            &["`kill-pane`"],
        ),
        (
            "[keybindings.mode-options.nope]\nexclusive = true\n",
            "keybindings.mode-options.nope",
            Fault::UnknownName,
            &["[keybindings.modes.nope]"],
        ),
        (
            "[keybindings.mode-options.resize]\nexclusiv = true\n",
            "keybindings.mode-options.resize.exclusiv",
            Fault::UnknownKey,
            &["exclusive"],
        ),
        (
            "[keybindings.modes.Big]\nx = \"detach\"\n",
            "keybindings.modes.Big",
            Fault::BadValue,
            &["invalid key mode name `Big`"],
        ),
        (
            "[keybindings.modes.resize]\n\"g\" = \"detach\"\n\"g x\" = \"detach\"\n",
            "keybindings.modes.resize.\"g x\"",
            Fault::BadChord,
            &["ambiguous prefix", "mode:resize g x"],
        ),
        (
            "[[hooks.pane-exited]]\naction = \"noop\"\n",
            "hooks.pane-exited",
            Fault::UnknownName,
            &["unknown hook event `pane-exited` (did you mean `pane-exit`?)"],
        ),
        (
            "[[hooks.pane-exit]]\nwhen = { exitcode = 0 }\naction = { kind = \"run\", command = \"true\" }\n",
            "hooks.pane-exit[0].when.exitcode",
            Fault::UnknownName,
            &[
                "context keys are exit-code, terminal-id",
                "did you mean `exit-code`?",
            ],
        ),
        // `-startswith` strips before the lookup; the full spelling is reported.
        (
            "[[hooks.after-new-pane]]\nwhen = { cwd-startswith = \"/x\" }\naction = \"noop\"\n",
            "hooks.after-new-pane[0].when.cwd-startswith",
            Fault::UnknownName,
            &["unknown when key `cwd-startswith`"],
        ),
        (
            "[[hooks.pane-exit]]\naction = { kind = \"run\", command = \"true\" }\n\n\
          [[hooks.pane-exit]]\naction = { kind = \"message\", text = \"bye\" }\n",
            "hooks.pane-exit[1].action",
            Fault::DeadAction,
            &["action `message` never executes server-side"],
        ),
        (
            "[[hooks.pane-exit]]\naction = { kind = \"run\", command = [] }\n",
            "hooks.pane-exit[0].action",
            Fault::DeadAction,
            &["no usable `command`"],
        ),
        (
            "[status]\nleft = [\"windws\"]\n",
            "status.left[0]",
            Fault::UnknownName,
            &["unknown widget kind `windws` (did you mean `windows`?)"],
        ),
        (
            "[status]\nright = [{ kind = \"time\", formt = \"%H\" }]\n",
            "status.right[0]",
            Fault::BadValue,
            &[
                "widget time",
                "unknown option `formt`",
                "did you mean `format`?",
            ],
        ),
        (
            "[status]\ncenter = [{ kind = \"session-name\", style = { colour = \"red\" } }]\n",
            "status.center[0]",
            Fault::BadValue,
            &["`style` must be a style table"],
        ),
        (
            "[theme]\nacent = \"#123456\"\n",
            "theme.acent",
            Fault::UnknownName,
            &["unknown theme slot `acent` (did you mean `accent`?)"],
        ),
        (
            "[theme]\nname = \"no-such-theme-xmi8j\"\n",
            "theme.name",
            Fault::UnknownName,
            &["no theme named 'no-such-theme-xmi8j'"],
        ),
        (
            "[theme]\nname = \"nord\"\nfile = \"/nonexistent/colors.toml\"\n",
            "theme.file",
            Fault::BadValue,
            &["/nonexistent/colors.toml"],
        ),
        (
            "[theme]\naccent = \"lime\"\n",
            "theme.accent",
            Fault::BadValue,
            &["`lime` is not a colour", "`#rrggbb`"],
        ),
    ];
    for &(input, path, fault, needles) in cases {
        let report = run(input);
        assert_eq!(paths(&report), vec![path], "{input:?}");
        let finding = &report.findings[0];
        assert_eq!(finding.fault, fault, "{input:?}");
        for needle in needles {
            assert!(
                finding.message.contains(needle),
                "{input:?}: {}",
                finding.message
            );
        }
        // Schema and semantic findings alike name the file to open.
        assert_eq!(
            finding.source,
            Some(LayerSource::User(PATH.into())),
            "{input:?}: origin was {}",
            finding.origin()
        );
    }
}

/// Every mistake in one pass, not one per edit-run cycle.
#[test]
fn every_finding_is_reported_in_one_pass() {
    let report = run(
        "[sidebar]\nenabledd = true\nwidht = 4\n\n[keybindings]\nwich-key = true\nwhich-key = \"yes\"\n",
    );
    let found = paths(&report);
    for want in [
        "sidebar.enabledd",
        "sidebar.widht",
        "keybindings.wich-key",
        "keybindings.which-key",
    ] {
        assert!(found.contains(&want), "missing {want} in {found:?}");
    }
    assert!(!report.truncated);

    let report = run(
        "[status]\nleft = [\"windws\", { kind = \"time\", formt = \"%H\" }]\nright = [\"not-even-close\"]\n",
    );
    assert_eq!(
        paths(&report),
        vec!["status.left[0]", "status.left[1]", "status.right[0]"]
    );
}

/// "No findings" must never be said about a file that was never read.
#[test]
fn unparseable_toml_is_an_error_not_a_clean_report() {
    assert!(check("this is not = = toml\n", Path::new(PATH)).is_err());
}

#[test]
fn share_entries_are_checked_for_grammar_uniqueness_and_exclude() {
    let bad = run(
        "[[share.entries]]\nname = \"My_Notes\"\npath = \"~/phux-check-share-a\"\nexclude = [\"a/b\"]\n",
    );
    let found = paths(&bad);
    assert!(found.contains(&"share.entries[0].name"), "{found:?}");
    assert!(found.contains(&"share.entries[0].exclude[0]"), "{found:?}");
    assert!(
        bad.findings.iter().any(|finding| {
            finding.path == "share.entries[0].name" && finding.message.contains("My_Notes")
        }),
        "{:?}",
        bad.findings
    );

    let dup = run(
        "[[share.entries]]\nname = \"notes\"\npath = \"~/phux-check-share-a\"\n\n\
         [[share.entries]]\nname = \"notes\"\npath = \"~/phux-check-share-b\"\n",
    );
    assert!(
        paths(&dup).contains(&"share.entries[1].name"),
        "{:?}",
        paths(&dup)
    );

    let clean = run(
        "[[share.entries]]\nname = \"my-notes\"\npath = \"~/phux-check-share-a\"\njoined = \"ro\"\nexclude = [\"box\"]\n",
    );
    assert!(
        clean
            .findings
            .iter()
            .all(|one| one.fault == Fault::NoEffect),
        "{clean:?}"
    );

    for name in ["notes/docs", "/notes", "notes/"] {
        let slash = run(&format!(
            "[[share.entries]]\nname = \"{name}\"\npath = \"~/phux-check-share-a\"\n"
        ));
        assert!(
            paths(&slash).contains(&"share.entries[0].name"),
            "{name}: {:?}",
            paths(&slash)
        );
        assert_eq!(slash.findings[0].severity, Severity::Error);
    }
}

#[test]
fn a_legacy_share_array_warns_and_still_loads() {
    let report = run("[[share]]\nname = \"notes\"\njoined = \"ro\"\nexclude = [\"sandbox\"]\n");
    assert!(report.is_ok(), "a warning is not an error: {report:?}");
    assert_eq!(paths(&report), vec!["share"], "{:?}", report.findings);
    let finding = &report.findings[0];
    assert_eq!(finding.severity, Severity::Warning);
    assert!(
        finding.message.contains("deprecated")
            && finding.message.contains("[[share.entries]]")
            && finding.message.contains("path"),
        "{}",
        finding.message
    );
}

#[test]
fn a_garbage_share_value_is_an_error() {
    let report = run("share = 1\n");
    assert!(!report.is_ok(), "{report:?}");
    assert_eq!(report.findings[0].severity, Severity::Error, "{report:?}");
}

/// As for a lab: the name may be a newer phux's plugin.
#[test]
fn a_built_in_plugin_this_phux_lacks_only_warns() {
    let report = run("[builtin-plugins]\ncontinum = true\n");
    assert!(report.is_ok(), "{report:?}");
    assert_eq!(paths(&report), vec!["builtin-plugins.continum"]);
    let finding = &report.findings[0];
    assert_eq!(finding.severity, Severity::Warning);
    let hint = "no built-in plugin called `continum` (did you mean `continuum`?)";
    assert!(finding.message.contains(hint), "{}", finding.message);
}

/// A newer phux may have labs this one lacks. Going back to this one runs its
/// check first, and that must not fail over a choice that does nothing here.
#[test]
fn a_lab_this_phux_lacks_only_warns() {
    let report = run("[labs]\nfrom-a-newer-phux = false\n");
    assert!(report.is_ok(), "{report:?}");
    assert_eq!(paths(&report), vec!["labs.from-a-newer-phux"]);
    let finding = &report.findings[0];
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(finding.fault, Fault::UnknownName);
    assert!(
        finding.message.contains("it does nothing"),
        "{}",
        finding.message
    );
}
