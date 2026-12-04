//! Reading a plugin's folder and the answers that let it run.

use super::*;

#[test]
fn a_folder_reads_regular_scripts_only_within_the_caps() {
    let plugin = board(&[]);
    plugin.write("README.md", "not a script");
    plugin.write(".hidden/x.js", "throw 1");
    std::fs::write(plugin.dir.path().join("outside.js"), "secret").expect("outside");
    #[cfg(unix)]
    {
        let root = plugin.root();
        std::os::unix::fs::symlink(plugin.dir.path().join("outside.js"), root.join("link.js"))
            .expect("file link");
        std::os::unix::fs::symlink(plugin.dir.path(), root.join("up")).expect("folder link");
    }
    let (scripts, _) = files::read(&plugin.root()).expect("reads");
    let paths: Vec<&str> = scripts.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        paths,
        ["fmt.js", "ui.js"],
        "no symlink, hidden or other file"
    );

    plugin.write(
        "big.js",
        &"x".repeat(usize::try_from(MAX_FILE).unwrap() + 1),
    );
    let why = files::read(&plugin.root()).expect_err("too big");
    assert!(why.contains("big.js"), "{why}");
    std::fs::remove_file(plugin.root().join("big.js")).expect("rm");

    for n in 0..4 {
        plugin.write(
            &format!("part{n}.js"),
            &"x".repeat(usize::try_from(MAX_FILE).unwrap() - 10),
        );
    }
    let why = files::read(&plugin.root()).expect_err("too much");
    assert!(why.contains("together"), "{why}");

    let many = board(&[]);
    for n in 0..MAX_FILES {
        many.write(&format!("lib/{n}.js"), "");
    }
    let why = files::read(&many.root()).expect_err("too many");
    assert!(why.contains("at most 64"), "{why}");
}

#[test]
fn the_answer_holds_for_exactly_what_was_allowed() {
    let plugin = board(&["panes.read"]);
    let ask = |plugin: &Plugin| {
        let found = plugin.found().remove(0);
        Ask {
            id: found.id,
            root: found.root,
            capabilities: found.ui.capabilities,
            hash: found.bundle.expect("bundle").hash,
        }
    };
    let first = ask(&plugin);
    let installed_parent = plugin.dir.path().canonicalize().expect("canonical");

    // Installed: a changed script asks again.
    let mut installed = trust(Some(&installed_parent));
    assert!(!installed.allows(&first), "nothing runs before an answer");
    installed.allow(&first);
    assert!(installed.allows(&first));
    plugin.write("fmt.js", "exports.label = () => 'changed';");
    let changed = ask(&plugin);
    assert_ne!(first.hash, changed.hash);
    assert!(!installed.allows(&changed), "an update asks again");

    // Linked: a save reloads without asking; a new capability asks.
    let mut linked = trust(None);
    linked.allow(&first);
    assert!(linked.allows(&changed), "a linked plugin reloads on save");
    plugin.manifest(&["panes.read", "panes.focus"], "");
    assert!(!linked.allows(&ask(&plugin)), "a new capability asks again");

    // Not now holds for this run; turning off forgets.
    linked.not_now(&first.id);
    assert!(linked.declined(&first.id));
    linked.forget(&first.id);
    assert!(!linked.allows(&first));
}

#[test]
fn answers_outlive_the_run_but_not_now_does_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let prefs = dir.path().join("prefs.json");
    let plugin = board(&[]);
    let found = plugin.found().remove(0);
    let ask = Ask {
        id: found.id.clone(),
        root: found.root.clone(),
        capabilities: Vec::new(),
        hash: found.bundle.expect("bundle").hash,
    };
    let mut first = Trust::with(Prefs::at(&prefs), None);
    first.allow(&ask);
    first.not_now("other.plugin");
    let next = Trust::with(Prefs::at(&prefs), None);
    assert!(next.allows(&ask), "kept across launches");
    assert!(!next.declined("other.plugin"), "not now asks next launch");
}
