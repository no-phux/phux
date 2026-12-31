//! Every argument that names a live thing completes it on Tab.

use crate::Cli;

/// Value names whose candidates a completer supplies: a TARGET is a live
/// session or pane, a SESSION a live session, a HOST a registered machine.
const COMPLETED: &[&str] = &["TARGET", "SESSION", "HOST"];

/// Commands whose TARGET is not a live thing: a machine not registered
/// yet, and a git worktree (a path or branch). The shell's own file
/// completion is the right offer there.
const NOT_LIVE: &[&str] = &[
    "phux host add",
    "phux worktree open",
    "phux worktree remove",
];

/// Commands whose `--session` is a name that nothing has yet, or a free label.
const NEW_SESSION: &[&str] = &["phux agent set", "phux new", "phux server"];

fn completed(names: &[&str]) -> bool {
    names.iter().any(|name| COMPLETED.contains(name))
}

/// Every visible command below `meta`, with its path.
pub(crate) fn walk<'a>(
    meta: &'a usage::spec::CommandMeta<'a>,
    path: &str,
    out: &mut Vec<(String, &'a usage::spec::CommandMeta<'a>)>,
) {
    out.push((path.to_owned(), meta));
    for sub in meta.subcommands {
        if !sub.hide {
            walk(sub, &format!("{path} {}", sub.cmd.name), out);
        }
    }
}

/// Without a completer the shell offers file names for `phux kill <Tab>`.
#[test]
fn every_target_and_host_arg_has_a_completer() {
    let mut commands = Vec::new();
    walk(Cli::spec().root, "phux", &mut commands);
    let mut problems = Vec::new();
    for (path, meta) in commands {
        if NOT_LIVE.contains(&path.as_str()) {
            continue;
        }
        for arg in meta.args.iter().filter(|arg| !arg.hide) {
            let mut names = arg.value_names().to_vec();
            names.push(arg.arg.name);
            if completed(&names) && arg.complete().is_none() {
                problems.push(format!("`{path}` argument {}", arg.arg.name));
            }
        }
        for flag in meta.flags.iter().filter(|flag| !flag.hide) {
            let mut names = flag.value_names().to_vec();
            names.extend(flag.value_name());
            if NEW_SESSION.contains(&path.as_str()) && names.contains(&"SESSION") {
                continue;
            }
            if completed(&names) && flag.complete().is_none() {
                problems.push(format!("`{path}` flag {names:?}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "add `complete = crate::commands::completers::targets` (or `sessions`, `hosts`):\n{}",
        problems.join("\n")
    );
}
