//! Every time-valued flag takes the one `DURATION` grammar
//! (`commands::duration`), so `30s`, `10m` and `2h` read the same on
//! every verb.

use crate::Cli;

/// Words in a flag's help that say it takes an amount of time.
const TIME_WORDS: &[&str] = &[
    "second",
    "seconds",
    "minute",
    "minutes",
    "millisecond",
    "milliseconds",
    "how long",
];

fn every_flag(
    meta: &usage::spec::CommandMeta<'_>,
    path: &str,
    out: &mut Vec<(String, String, Option<String>)>,
) {
    for flag in meta.flags {
        if flag.hide || !flag.flag.takes_value {
            continue;
        }
        let help = flag.long_help.or(flag.help).unwrap_or_default();
        let name = flag.flag.longs.first().copied().unwrap_or(flag.flag.name);
        out.push((
            format!("{path} --{name}"),
            help.to_owned(),
            flag.value_name.map(str::to_owned),
        ));
    }
    for sub in meta.subcommands {
        if sub.hide || sub.cmd.name == "help" {
            continue;
        }
        every_flag(sub, &format!("{path} {}", sub.cmd.name), out);
    }
}

/// Flag names that only ever hold a time span.
const TIME_NAMES: &[&str] = &[
    "timeout",
    "interval",
    "ttl",
    "expires",
    "expires-in",
    "linger",
    "duration",
    "idle-limit",
];

fn named_for_time(path: &str) -> bool {
    path.rsplit_once(" --")
        .is_some_and(|(_, name)| TIME_NAMES.contains(&name))
}

fn says_time(help: &str) -> bool {
    let lower = help.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != ' ')
        .any(|clause| {
            TIME_WORDS.iter().any(|word| {
                clause
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .windows(word.split(' ').count())
                    .any(|run| run.join(" ") == *word)
            })
        })
}

#[test]
fn time_flags_take_one_duration_grammar() {
    let mut flags = Vec::new();
    every_flag(Cli::spec().root, "phux", &mut flags);
    let problems: Vec<String> = flags
        .iter()
        .filter(|(path, help, value)| {
            (says_time(help) || named_for_time(path)) && value.as_deref() != Some("DURATION")
        })
        .map(|(path, _, value)| format!("{path} takes {value:?}"))
        .collect();
    assert!(
        problems.is_empty(),
        "time-valued flags must say `value_name = \"DURATION\"` and parse with \
         `commands::duration::DurationArg`:\n{}",
        problems.join("\n")
    );
}

#[test]
fn duration_flags_are_parsed_as_durations() {
    let mut flags = Vec::new();
    every_flag(Cli::spec().root, "phux", &mut flags);
    let durations = flags
        .iter()
        .filter(|(_, _, value)| value.as_deref() == Some("DURATION"))
        .count();
    assert!(durations >= 40, "only {durations} DURATION flags");
    for args in [
        &["phux", "wait", "--timeout", "2m", "x"][..],
        &["phux", "run", "--timeout", "90s", "x", "true"],
        &["phux", "wait", "--timeout", "30", "x"],
        &["phux", "pair", "--expires", "1h30m"],
    ] {
        assert!(crate::parse_cli(args.iter().copied()).is_ok(), "{args:?}");
    }
    for args in [
        &["phux", "wait", "--timeout", "soon", "x"][..],
        &["phux", "pair", "--expires", "31d"],
    ] {
        assert!(crate::parse_cli(args.iter().copied()).is_err(), "{args:?}");
    }
}
