use super::{Asks, C, asks, of, only_here};

fn parsed(line: &str) -> crate::commands::Command {
    let argv = std::iter::once("phux").chain(line.split(' '));
    crate::parse_cli(argv)
        .ok()
        .and_then(|cli| cli.command)
        .unwrap_or_else(|| panic!("{line} does not parse"))
}

#[test]
fn a_verb_that_takes_targets_says_which_words_they_are() {
    for (line, want) in [
        ("spawn --target box/@1", vec!["box/@1"]),
        ("spawn --session box/work", vec!["box/work"]),
        ("insert-pane box/@1 box/@2", vec!["box/@1", "box/@2"]),
        ("mv box/@1 box/work", vec!["box/@1", "box/work"]),
        ("swap-pane box/@1 box/@2", vec!["box/@1", "box/@2"]),
        ("git status box/@1", vec!["box/@1"]),
        ("upload box/@1 file", vec!["box/@1"]),
        ("rename box/work new", vec!["box/work"]),
        ("resource show box/@1", vec!["box/@1"]),
        ("agent tree snapshot box/@1", vec!["box/@1"]),
        ("agent app run --pane box/@1 xterm", vec!["box/@1"]),
        ("chat send box/plan -m hi", vec!["box/plan"]),
        ("chat add box/plan box/@1", vec!["box/@1", "box/plan"]),
        ("ls", vec![]),
    ] {
        let mut command = parsed(line);
        let mut named = of(&mut command).0;
        named.sort();
        assert_eq!(named, want, "{line}");
    }
}

/// Something that the argument with these `choices` takes.
fn any_of(choices: &[&'static str], name: &str) -> &'static str {
    match name {
        "COLSxROWS" => "80x24",
        "ttl" => "5m",
        _ => choices.first().copied().unwrap_or("1"),
    }
}

/// `phux VERB` with `box/@1` for each argument that is completed as a target.
fn lines_with_a_target() -> Vec<Vec<String>> {
    // What else is completed: a host, a theme, a project.
    let other = |path: &str, words: &[&str]| {
        path.starts_with("phux theme")
            || path.starts_with("phux project") && !path.ends_with("link")
            || words.iter().any(|word| word.eq_ignore_ascii_case("host"))
    };
    let mut verbs = Vec::new();
    crate::help_inventory::completers::walk(crate::Cli::spec().root, "phux", &mut verbs);
    let mut lines = Vec::new();
    for (path, meta) in verbs {
        let line = |taken: Option<&str>, flag: Option<&str>| {
            let mut words: Vec<String> = path.split(' ').map(str::to_owned).collect();
            for needed in meta.flags.iter().filter(|flag| flag.required()) {
                let name = needed.flag.longs.first().copied().unwrap_or_default();
                words.push(format!("--{name}"));
                words.push(any_of(needed.choices(), name).to_owned());
            }
            if let Some(flag) = flag {
                words.extend([format!("--{flag}"), "box/@1".to_owned()]);
            }
            for arg in meta.args {
                let name = arg.arg.name;
                if name == "COMMAND" {
                    words.push("--".to_owned());
                }
                if taken == Some(name) {
                    words.push("box/@1".to_owned());
                } else if arg.required() {
                    words.push(any_of(arg.choices(), name).to_owned());
                }
            }
            words
        };
        for arg in meta.args.iter().filter(|arg| arg.complete().is_some()) {
            if !other(&path, arg.value_names()) && !other(&path, &[arg.arg.name]) {
                lines.push(line(Some(arg.arg.name), None));
            }
        }
        for flag in meta.flags.iter().filter(|flag| flag.complete().is_some()) {
            if !other(&path, flag.value_name().as_slice()) {
                lines.push(line(None, flag.flag.longs.first().copied()));
            }
        }
    }
    lines
}

#[test]
fn every_verb_with_a_target_says_where_it_may_be() {
    let lines = lines_with_a_target();
    assert!(lines.len() > 50, "{lines:?}");
    let mut unsaid = Vec::new();
    for line in lines {
        let said = line.join(" ");
        let mut command = match crate::parse_cli(line).map(|cli| cli.command) {
            Ok(Some(command)) => command,
            other => {
                unsaid.push(format!("{said}: {:?}", other.err()));
                continue;
            }
        };
        // These open the way there themselves.
        let known = matches!(command, C::Attach(_) | C::Cp(_) | C::Ls(_))
            || only_here(&command).is_some()
            || of(&mut command).0.iter().any(|target| *target == "box/@1");
        if !known {
            unsaid.push(said);
        }
    }
    assert!(unsaid.is_empty(), "{}", unsaid.join("\n"));
}

#[test]
fn a_verb_changes_something_unless_it_is_known_to_read() {
    for line in [
        "snapshot a",
        "git status a",
        "tag ls a",
        "agent show a",
        "chat read a",
    ] {
        assert!(asks(&parsed(line)) == Asks::Read, "{line}");
    }
    for line in [
        "kill a",
        "tag add a x",
        "mv a b",
        "spawn --target a",
        "rename a b",
        "rm a",
        "chat send a -m hi",
    ] {
        assert!(asks(&parsed(line)) == Asks::Change, "{line}");
    }
}

#[test]
fn a_verb_that_uses_this_computer_says_why() {
    for line in [
        "launch --target box/@1 claude",
        "agent fork box/@1",
        "play tape.cast box/@1",
        "detach box/@1",
        "web box/@1",
        "lua do --session box/@1 go",
        "chat invite box/@1 Ana",
    ] {
        let command = parsed(line);
        let (target, why, _) = only_here(&command).unwrap_or_default();
        assert_eq!(target, "box/@1", "{line}");
        assert!(why.contains("this computer"), "{line}");
    }
}

/// The words that say which command it is, and the flag of each target.
fn ways(line: &str) -> Vec<(Vec<&str>, Option<&str>)> {
    let is_target = |word: &str| ["A", "B", "E", "box/@1"].contains(&word);
    let is_verb = |word: &&str| word.starts_with(|c: char| c.is_ascii_lowercase());
    let words: Vec<_> = line.split(' ').collect();
    let verb = words.iter().copied().take_while(is_verb);
    let verb: Vec<_> = verb.take_while(|word| !is_target(word)).collect();
    let targets = words.windows(2).filter(|pair| is_target(pair[1]));
    let takes_it = |flag: &str| flag.starts_with("--") && !["--json", "--yes"].contains(&flag);
    let flags = targets.map(|pair| takes_it(pair[0]).then_some(pair[0]));
    flags.map(|flag| (verb.clone(), flag)).collect()
}

/// A test with two servers runs those lines, and reads how they name a pane.
#[test]
fn every_verb_with_a_target_is_tried_on_another_computer() {
    let tried: Vec<_> = include_str!("../../../../tests/far_verbs.txt")
        .lines()
        .flat_map(ways)
        .collect();
    let mut missing = lines_with_a_target();
    missing.retain(|line| {
        let is_here = crate::parse_cli(line.clone())
            .ok()
            .and_then(|cli| cli.command)
            // This one shows it, and says nothing of it.
            .is_none_or(|command| {
                matches!(command, C::Attach(_)) || only_here(&command).is_some()
            });
        let line = line[1..].join(" ");
        !is_here && !ways(&line).iter().all(|way| tried.contains(way))
    });
    assert!(missing.is_empty(), "add to far_verbs.txt: {missing:?}");
}
