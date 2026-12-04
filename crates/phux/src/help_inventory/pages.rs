//! Lints over every visible help page and topic: the words it uses,
//! its width, its flags' shared text, its examples and its See also
//! links.

use crate::Cli;

/// Every visible command below `meta` (and `meta` itself), with its path.
fn visible_commands<'a>(
    meta: &'a usage::spec::CommandMeta<'a>,
    path: &str,
    out: &mut Vec<(String, &'a usage::spec::CommandMeta<'a>)>,
) {
    out.push((path.to_owned(), meta));
    for sub in meta.subcommands {
        if sub.hide || sub.cmd.name == "help" {
            continue;
        }
        visible_commands(sub, &format!("{path} {}", sub.cmd.name), out);
    }
}

fn all_visible_commands() -> Vec<(String, &'static usage::spec::CommandMeta<'static>)> {
    let mut out = Vec::new();
    visible_commands(Cli::spec().root, "phux", &mut out);
    out
}

/// Every page a reader can reach: each visible command's long page, the
/// `phux help all` inventory, and every help topic, with a label.
fn every_page_and_topic() -> Vec<(String, String)> {
    let mut pages: Vec<(String, String)> = all_visible_commands()
        .into_iter()
        .map(|(path, meta)| {
            let page = crate::render_help_page(meta.cmd, true, usage::help::Style::PLAIN)
                .unwrap_or_default();
            (path, page)
        })
        .collect();
    for topic in crate::help::topic_names() {
        let page = crate::help_topic(topic).expect("a listed topic renders");
        pages.push((format!("phux help {topic}"), page));
    }
    pages
}

/// Each visible command's prose, labelled by command path: its
/// descriptions and those of its visible flags, arguments, and choices.
/// Names, value names, and examples are syntax, not prose.
fn every_prose() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (path, meta) in all_visible_commands() {
        let mut texts: Vec<&str> = Vec::new();
        texts.extend(meta.about);
        texts.extend(meta.long_about);
        texts.extend(meta.extra.before_help);
        texts.extend(meta.extra.before_long_help);
        texts.extend(meta.extra.after_help);
        texts.extend(meta.extra.after_long_help);
        for flag in meta.flags.iter().filter(|flag| !flag.hide) {
            texts.extend(flag.help);
            texts.extend(flag.long_help);
        }
        for arg in meta.args.iter().filter(|arg| !arg.hide) {
            texts.extend(arg.help);
            texts.extend(arg.long_help);
            for choice in arg.choice_details {
                texts.extend(choice.help);
            }
        }
        out.push((path, texts.join("\n")));
    }
    for topic in crate::help::topic_names() {
        if topic == "all" {
            continue;
        }
        let page = crate::help_topic(topic).expect("a listed topic renders");
        out.push((format!("phux help {topic}"), page));
    }
    out
}

/// `text` with every backtick code span removed: literal syntax such as
/// `--role satellite` or `window-size` names something; it is not prose.
fn without_code_spans(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    for c in text.chars() {
        if c == '`' {
            in_code = !in_code;
            out.push(' ');
        } else if !in_code {
            out.push(c);
        }
    }
    out
}

/// The words of `text`, split on anything but letters, digits, `_`, and `-`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|word| !word.is_empty())
}

/// The two nouns the help uses for the layout: a session holds tabs, a
/// tab holds panes. The old names (window and group for a tab; member or
/// a capitalised Terminal for a pane) are refused in help prose. A window
/// in the operating system's sense (an app's window, a display) is written
/// in one of the allowed phrases.
#[test]
fn help_says_tab_and_pane() {
    /// Old names for a tab (window, group) and a pane (member), any case.
    const BANNED: &[&str] = &["window", "windows", "group", "groups", "member", "members"];
    /// Phrases where `window` or `group` is the operating system's, not a tab.
    const ALLOWED: &[&str] = &[
        "process group",
        "window or display",
        "window or a display",
        "windows and displays",
        "displays and windows",
        "native terminal window",
        "no window on screen",
        "app's window",
        "the window as",
        "window id",
        "mirrored window",
    ];
    let mut problems = Vec::new();
    for (path, prose) in every_prose() {
        let text = without_code_spans(&prose).replace('\n', " ");
        let mut lower = text.to_lowercase();
        for phrase in ALLOWED {
            lower = lower.replace(phrase, " ");
        }
        for word in words(&lower).filter(|word| BANNED.contains(word)) {
            problems.push(format!("`{path}`: {word:?}"));
        }
        // A pane is a pane; a lowercase terminal is what a user types into.
        for word in words(&text).filter(|word| matches!(*word, "Terminal" | "Terminals")) {
            problems.push(format!("`{path}`: {word:?}"));
        }
        if lower.contains("slot tab") {
            problems.push(format!("`{path}`: \"slot tab\""));
        }
    }
    problems.dedup();
    assert!(
        problems.is_empty(),
        "help prose uses an old name for a tab or a pane (say tab or pane):\n{}",
        problems.join("\n")
    );
}

/// Internal names a user of an installed binary has no way to look up:
/// schema ids, capability names, protocol and implementation terms.
#[test]
fn help_prose_explains_instead_of_naming_internals() {
    /// Refused anywhere in prose, code spans included.
    const ANYWHERE: &[&str] = &[
        "keyed_signal",
        "SPAWN_RESOURCE",
        "OSC-133",
        "OSC 133",
        "OSC133",
    ];
    /// Refused as a word in prose outside code spans.
    const WORDS: &[&str] = &["PTY", "PTYs", "keeper", "satellite", "satellites"];
    let mut problems = Vec::new();
    for (path, prose) in every_prose() {
        // Rendered from the exit-code table, which states the statuses
        // scripts branch on; its wording is maintained with that table.
        if path == "phux help exit-codes" {
            continue;
        }
        for jargon in ANYWHERE {
            if prose.contains(jargon) {
                problems.push(format!("`{path}`: {jargon}"));
            }
        }
        for word in words(&prose) {
            if let Some(rest) = word.strip_prefix("phux.")
                && rest.contains("/v")
            {
                problems.push(format!("`{path}`: schema id {word}"));
            }
        }
        let text = without_code_spans(&prose);
        for word in words(&text) {
            if WORDS.contains(&word) || WORDS.contains(&word.to_lowercase().as_str()) {
                problems.push(format!("`{path}`: {word}"));
            }
        }
    }
    problems.dedup();
    assert!(
        problems.is_empty(),
        "help prose names internals; say what they mean instead:\n{}",
        problems.join("\n")
    );
}

#[test]
fn every_page_and_topic_fits_eighty_columns() {
    let mut problems = Vec::new();
    for (path, page) in every_page_and_topic() {
        for line in page.lines() {
            let width = line.chars().count();
            if width > 80 {
                problems.push(format!("`{path}` ({width}): {line}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} help line(s) wider than 80 columns:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The one description every `--json` flag carries; what the document
/// holds is the verb's own page, and the shared contract is a topic.
const JSON_FLAG_HELP: &str = "Print JSON instead of text (`phux help json`).";

#[test]
fn every_json_flag_says_the_same_thing() {
    let mut problems = Vec::new();
    for (path, meta) in all_visible_commands() {
        for flag in meta.flags {
            if flag.hide || !flag.flag.longs.contains(&"json") {
                continue;
            }
            let help = flag.long_help.or(flag.help).unwrap_or_default();
            if help.trim_end_matches('.') != JSON_FLAG_HELP.trim_end_matches('.') {
                problems.push(format!("`{path} --json`: {help:?}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "--json must read {JSON_FLAG_HELP:?} everywhere:\n{}",
        problems.join("\n")
    );
}

/// The `Global flags:` block of one page: its rows, whitespace-normalised.
fn global_block(page: &str) -> Option<Vec<String>> {
    let start = page.find("\nGlobal flags:\n")?;
    Some(
        page[start + "\nGlobal flags:\n".len()..]
            .lines()
            .take_while(|line| !line.trim().is_empty())
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect(),
    )
}

/// Every page below the root ends its flags with the same global block,
/// one unwrapped row per flag, so a reader learns it once. It opens with
/// the program's own globals; a group verb's globals (`phux pair --json`)
/// follow on its subcommands' pages.
#[test]
fn every_page_carries_the_same_global_block() {
    let mut first_rows = std::collections::BTreeMap::<String, Vec<String>>::new();
    let mut problems = Vec::new();
    for (path, meta) in all_visible_commands() {
        if path == "phux" {
            continue;
        }
        let page =
            crate::render_help_page(meta.cmd, true, usage::help::Style::PLAIN).unwrap_or_default();
        let Some(block) = global_block(&page) else {
            problems.push(format!("`{path}` has no `Global flags:` block"));
            continue;
        };
        if let Some(wrapped) = block.iter().find(|row| !row.starts_with('-')) {
            problems.push(format!("`{path}` wraps a global flag: {wrapped:?}"));
        }
        if let Some(first) = block.first() {
            first_rows.entry(first.clone()).or_default().push(path);
        }
    }
    if first_rows.len() > 1 {
        problems.push(format!("the global block differs: {first_rows:#?}"));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The command words of one example, for each `phux` invocation in it: a
/// pipeline (`git diff | phux paste review`) may feed one, and a
/// redirection (`> FILE`) ends the words the command itself reads.
fn example_invocations(code: &str) -> Vec<Vec<String>> {
    let words = shell_words::split(code).unwrap_or_default();
    words
        .split(|word| word == "|")
        .map(|stage| {
            stage
                .iter()
                .take_while(|word| !word.starts_with('>') && !word.starts_with('<'))
                .cloned()
                .collect::<Vec<_>>()
        })
        .filter(|stage| stage.first().is_some_and(|word| word == "phux"))
        .collect()
}

/// Every visible verb's page ends with examples, rendered by the help
/// renderer under its own heading after the flags, and each example is a
/// command line the parser accepts.
#[test]
fn every_visible_verb_has_examples_that_parse() {
    let mut problems = Vec::new();
    for sub in Cli::spec().root.subcommands {
        if sub.hide || sub.cmd.name == "help" {
            continue;
        }
        let verb = sub.cmd.name;
        if sub.extra.examples.is_empty() {
            problems.push(format!("`phux {verb}` has no examples"));
        }
        for example in sub.extra.examples {
            let invocations = example_invocations(example.code);
            if !invocations.iter().any(|words| {
                words
                    .get(1)
                    .is_some_and(|word| word == verb || sub.cmd.aliases.contains(&word.as_str()))
            }) {
                problems.push(format!(
                    "`phux {verb}` example does not run it: {:?}",
                    example.code
                ));
            }
            for words in invocations {
                if let Err(err) = crate::parse_cli(&words) {
                    problems.push(format!(
                        "`phux {verb}` example does not parse: {:?}\n    {err}",
                        example.code
                    ));
                }
            }
        }
    }
    for (path, meta) in all_visible_commands() {
        let prose = [meta.about, meta.long_about];
        if prose
            .iter()
            .flatten()
            .any(|text| text.contains("Examples:") || text.contains("Example:"))
        {
            problems.push(format!(
                "`{path}` writes examples into its description; declare them \
                 with `#[usage(example = \"...\")]` so they render after the flags"
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{} example problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// A long page opens with the command's summary, exactly as its parent's
/// command list shows it: one unpunctuated line, then the detail.
#[test]
fn long_pages_open_with_the_summary() {
    let mut problems = Vec::new();
    for (path, meta) in all_visible_commands() {
        let (Some(about), Some(long)) = (meta.about, meta.long_about) else {
            continue;
        };
        let first = long.split("\n\n").next().unwrap_or(long).trim();
        if first != about.trim() {
            problems.push(format!("`{path}`: {first:?} vs summary {about:?}"));
        }
    }
    assert!(
        problems.is_empty(),
        "{} long page(s) open with something other than the summary:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Verbs that overlap point at each other, so a reader on the wrong page
/// finds the right one.
#[test]
fn overlapping_verbs_say_see_also() {
    const OVERLAPS: &[&[&str]] = &[
        &["kill", "rm"],
        &["update", "upgrade"],
        &["mail", "chat"],
        &["restore", "relaunch", "mission restore"],
        &["archive", "mission archive"],
        &["take", "give", "claim"],
        &["cp", "upload", "download", "share"],
        &["server", "service"],
        &["ls", "status"],
    ];
    let commands = all_visible_commands();
    let mut problems = Vec::new();
    for set in OVERLAPS {
        for verb in *set {
            let path = format!("phux {verb}");
            let Some((_, meta)) = commands.iter().find(|(p, _)| *p == path) else {
                problems.push(format!("`{path}` is not a visible command"));
                continue;
            };
            let page = crate::render_help_page(meta.cmd, true, usage::help::Style::PLAIN)
                .unwrap_or_default();
            let Some(at) = page.find("See also:") else {
                problems.push(format!("`{path}` has no `See also:` line"));
                continue;
            };
            let see_also = page[at..].replace('\n', " ");
            for other in set.iter().filter(|other| *other != verb) {
                let partner = format!("`phux {other}`");
                let related =
                    (*verb == "take" || *verb == "give") && (*other == "take" || *other == "give");
                if !related && !see_also.contains(&partner) {
                    problems.push(format!("`{path}` See also does not name {partner}"));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} See also problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}
