//! `phux man` — the phux(1) manual page, as roff on stdout.
//!
//! One page: the root help as DESCRIPTION, then every visible command's
//! help under COMMANDS, from the same text as `docs/reference/cli.md`
//! ([`crate::refdocs::cli::help_sections`]), so `man phux` matches the
//! binary that wrote it. Then the conventional sections, from the same
//! sources as their `phux help` topics: TARGETS, JSON OUTPUT, ENVIRONMENT,
//! EXIT STATUS and FILES. Packagers run it at install time into
//! `man1/phux.1`. Contacts no server and reads no config.

use std::fmt::Write as _;
use std::process::ExitCode;

/// Print the manual page.
pub(crate) fn run() -> ExitCode {
    crate::output::bytes(page().as_bytes());
    ExitCode::SUCCESS
}

/// The whole page. Help text goes in no-fill blocks, so its columns and
/// examples keep their layout.
fn page() -> String {
    let mut out = format!(
        ".TH PHUX 1 \"\" \"{}\" \"User Commands\"\n.SH NAME\nphux \\- {}\n",
        escape(&crate::banner()),
        escape(env!("CARGO_PKG_DESCRIPTION")),
    );
    for (i, (path, help)) in crate::refdocs::cli::help_sections().iter().enumerate() {
        match i {
            0 => out.push_str(".SH DESCRIPTION\n"),
            1 => out.push_str(".SH COMMANDS\n"),
            _ => {}
        }
        if i > 0 {
            let _ = writeln!(out, ".SS {}", escape(path));
        }
        out.push_str(".nf\n");
        for line in help.lines() {
            let _ = writeln!(out, "{}", escape(line));
        }
        out.push_str(".fi\n");
    }
    for topic in ["targets", "json"] {
        push_topic(
            &mut out,
            &crate::help::help_topic(topic).unwrap_or_default(),
        );
    }
    out.push_str(".SH ENVIRONMENT\n");
    for spec in crate::environment::ENV_VARS {
        push_tagged(&mut out, spec.name, spec.lines);
    }
    out.push_str(".SH EXIT STATUS\n");
    for spec in crate::exit_codes::EXIT_CODES {
        push_tagged(&mut out, &spec.code.to_string(), spec.lines);
    }
    out.push_str(".SH FILES\n");
    for (path, lines) in FILES {
        push_tagged(&mut out, path, lines);
    }
    out.push_str(".SH SEE ALSO\nhttps://phux.sh/docs\n");
    out
}

/// The files a reader looks for first; `docs/reference/files.md` has the
/// rest, and `phux doctor` prints the resolved paths.
const FILES: &[(&str, &[&str])] = &[
    (
        "$XDG_CONFIG_HOME/phux/config.toml",
        &["The configuration (`phux config path`); ~/.config when unset."],
    ),
    (
        "$XDG_RUNTIME_DIR/phux/phux2.sock",
        &["The server socket, unless PHUX_SOCKET or --socket names another."],
    ),
    (
        "$XDG_STATE_HOME/phux/server.log",
        &["The server log; ~/.local/state when XDG_STATE_HOME is unset."],
    ),
];

/// A help topic as its own section: the topic's first line is the heading,
/// and the body keeps its columns in a no-fill block.
fn push_topic(out: &mut String, topic: &str) {
    let mut lines = topic.lines();
    let Some(heading) = lines.next() else {
        return;
    };
    let _ = writeln!(out, ".SH {}", escape(heading));
    out.push_str(".nf\n");
    for line in lines {
        let _ = writeln!(out, "{}", escape(line.strip_prefix("  ").unwrap_or(line)));
    }
    out.push_str(".fi\n");
}

/// One tagged paragraph: `tag` on its own line, then its meaning.
fn push_tagged(out: &mut String, tag: &str, lines: &[&str]) {
    let _ = writeln!(out, ".TP\n{}", escape(tag));
    let _ = writeln!(out, "{}", escape(&lines.join(" ")));
}

/// Make `text` literal roff: backslashes and hyphens escaped (a bare `-`
/// may render as a typographic hyphen that breaks a pasted flag), and a
/// leading `.` or `'` kept from reading as a request.
fn escape(text: &str) -> String {
    let body = text.replace('\\', "\\e").replace('-', "\\-");
    if body.starts_with(['.', '\'']) {
        format!("\\&{body}")
    } else {
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{escape, page};

    #[test]
    fn escapes_what_roff_would_read() {
        assert_eq!(escape("--json"), "\\-\\-json");
        assert_eq!(escape(r"a\b"), r"a\eb");
        assert_eq!(escape(".hidden"), "\\&.hidden");
        assert_eq!(escape("'quoted"), "\\&'quoted");
    }

    /// Only the page's own requests start a line with `.`, and every
    /// command has its section.
    #[test]
    fn page_is_well_formed_roff_with_every_command() {
        let page = page();
        assert!(page.starts_with(".TH PHUX 1 "));
        for line in page.lines().filter(|line| line.starts_with(['.', '\''])) {
            let request = line.split(' ').next().unwrap_or_default();
            assert!(
                [".TH", ".SH", ".SS", ".TP", ".nf", ".fi"].contains(&request),
                "help text leaked a roff request: {line:?}"
            );
        }
        assert!(page.contains("\n.SS phux agent set\n"));
        assert!(page.contains("\n.SS phux man\n"));
    }

    /// `man phux` carries the sections a reader searches for, from the
    /// same tables as `phux help environment` and `phux help exit-codes`.
    #[test]
    fn page_has_the_conventional_sections() {
        let page = page();
        for section in [
            ".SH TARGETS\n",
            ".SH JSON OUTPUT\n",
            ".SH ENVIRONMENT\n",
            ".SH EXIT STATUS\n",
            ".SH FILES\n",
        ] {
            assert!(page.contains(section), "missing {section:?}");
        }
        assert!(page.contains(".TP\nNO_COLOR\n"));
        for spec in crate::exit_codes::EXIT_CODES {
            assert!(
                page.contains(&format!(".TP\n{}\n", spec.code)),
                "no EXIT STATUS row for {}",
                spec.code
            );
        }
        let see_also = page.find(".SH SEE ALSO").expect("see also");
        assert!(page.find(".SH EXIT STATUS").expect("exit status") < see_also);
    }
}
