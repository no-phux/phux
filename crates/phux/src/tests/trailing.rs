//! Words for another program, after `--`.

use usage::DoubleDash;

use super::*;

/// The commands whose trailing words can be taken for a word before them that
/// may be left out.
fn mistaken(cmd: &usage::Command<'_>, path: &str, found: &mut Vec<String>) {
    let path = format!("{path} {}", cmd.name);
    let mut may_be_absent = false;
    for arg in cmd.args {
        if may_be_absent && arg.double_dash == DoubleDash::Automatic {
            found.push(format!("{path}: {}", arg.name));
        }
        may_be_absent |= !arg.required;
    }
    for sub in cmd.subcommands {
        mistaken(sub, &path, found);
    }
}

#[test]
fn trailing_words_are_never_an_absent_word_before_them() {
    let mut found = Vec::new();
    mistaken(Cli::command(), "", &mut found);
    assert!(
        found.is_empty(),
        "these need `double_dash = \"required\"`: {found:?}"
    );
}

#[test]
fn what_follows_the_dashes_of_launch_is_the_agents() {
    let words = |line: &str| match parse(line).map(|cli| cli.command) {
        Ok(Some(Command::Launch(args))) => (args.integration, args.extra.join(" ")),
        other => panic!("{line}: {other:?}"),
    };
    let (named, extra) = words("phux launch codex -- --model o3");
    assert_eq!((named.as_deref(), &*extra), (Some("codex"), "--model o3"));
    let (named, extra) = words("phux launch -- --model o3");
    assert_eq!((named, &*extra), (None, "--model o3"));
    assert_parses(&[("phux launch codex o3", false)]);
}
