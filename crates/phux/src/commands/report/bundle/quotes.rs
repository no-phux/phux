//! Leaves out of a log what a panic quotes. Cutting a string in the middle of a
//! character, for one, puts the string into the message, and that may be from a
//! pane. A report is made to be handed on; the log itself keeps all of it.

/// What is said of a message that is left out: the first of these that it has.
const KINDS: &[&str] = &[
    "is not a char boundary",
    "out of bounds",
    "out of range",
    "called `Option::unwrap()` on a `None` value",
    "called `Result::unwrap()` on an `Err` value",
    "already borrowed",
    "already mutably borrowed",
    "attempt to",
    "assertion",
    "entered unreachable code",
    "capacity overflow",
];

enum At {
    /// Before the first whole record: it may be the rest of a message.
    Middle,
    Record,
    /// In a panic's message, up to the backtrace.
    Message(String),
    Backtrace,
}

/// `log` with only the time, the place, the kind and the functions of a panic.
pub(super) fn without(log: &str) -> String {
    let mut out = String::new();
    let mut at = At::Middle;
    for line in log.lines() {
        if let Some(record) = json(line) {
            say(&mut out, &record);
            at = At::Record;
        } else if let Some(place) = panicked(line) {
            say(&mut out, place);
            at = At::Message(String::new());
        } else if let Some((place, rest)) = trapped(line) {
            say(&mut out, place);
            at = At::Message(format!("{rest}\n"));
        } else if line.starts_with(super::crash::START) || line.starts_with("blood crash: ") {
            say(&mut out, line);
            at = At::Backtrace;
        } else if starts_record(line) {
            say(&mut out, line);
            at = At::Record;
        } else {
            match &mut at {
                At::Record => say(&mut out, line),
                At::Backtrace if is_frame(line) => say(&mut out, line),
                At::Middle | At::Backtrace => {}
                At::Message(said) => {
                    if let Some((message, first)) = backtrace(line) {
                        said.push_str(message);
                        say(&mut out, &left_out(said));
                        if is_frame(first) {
                            say(&mut out, first);
                        }
                        at = At::Backtrace;
                    } else {
                        said.push_str(line);
                        said.push('\n');
                    }
                }
            }
        }
    }
    if let At::Message(said) = at {
        say(&mut out, &left_out(&said));
    }
    out
}

fn say(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

fn left_out(message: &str) -> String {
    let kind = KINDS.iter().find(|kind| message.contains(**kind));
    format!(
        "[message left out: {}]",
        kind.map_or("no known kind", |kind| kind)
    )
}

/// The line up to the place of a panic, when it reports one. Its message
/// starts after the place.
fn panicked(line: &str) -> Option<&str> {
    let ours = (starts_record(line) && line.contains("panic.message="))
        || line.starts_with("server panic (synchronous crash record)");
    if !ours && !line.starts_with("thread '") {
        return None;
    }
    let mark = "panicked at ";
    let start = line.find(mark)? + mark.len();
    // `file:line:column:`
    let end = line[start..]
        .match_indices(':')
        .nth(2)
        .map_or(0, |(at, _)| at);
    Some(&line[..start + end])
}

/// `blood trap: bounds_check in f at a.blood:3: index 4 out of bounds`, in two
/// after the place.
fn trapped(line: &str) -> Option<(&str, &str)> {
    let trap = line.strip_prefix("blood trap: ")?;
    // One that names no place may say anything.
    let head = trap.find(": ").map_or(trap, |end| &trap[..end]);
    let place = head.find(" at ").map_or(0, |at| {
        let line = head[at..].find(".blood:").map_or(0, |n| at + n + 7);
        let digits = head[line..].bytes().take_while(u8::is_ascii_digit).count();
        line + digits
    });
    Some(line.split_at("blood trap: ".len() + place))
}

/// The two sides of the mark that ends a message.
fn backtrace(line: &str) -> Option<(&str, &str)> {
    ["panic.backtrace=", " backtrace=", "stack backtrace:"]
        .iter()
        .find_map(|mark| line.split_once(mark))
        .or_else(|| {
            (line == "backtrace:" || line.starts_with("note: run with")).then_some(("", ""))
        })
}

fn is_frame(line: &str) -> bool {
    let text = line.trim_start();
    let numbered = text
        .split_once(": ")
        .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // Blood's are `#0 bphux.main (0x…)`.
    numbered || (text.len() < line.len() && (text.starts_with("at ") || text.starts_with('#')))
}

/// `2026-12-25T03:07:19.006983Z  INFO …`
fn starts_record(line: &str) -> bool {
    let form = b"0000-00-00T00:00:00";
    line.len() > form.len()
        && form.iter().zip(line.bytes()).all(|(want, is)| match want {
            b'0' => is.is_ascii_digit(),
            _ => *want == is,
        })
}

/// A record of `PHUX_LOG_FORMAT=json`, which is a line whatever is in it.
fn json(line: &str) -> Option<String> {
    let mut record: serde_json::Value = serde_json::from_str(line).ok()?;
    record.get("timestamp")?;
    if let Some(message) = record.pointer_mut("/fields/panic.message") {
        *message = left_out(&message.to_string()).into();
    }
    Some(record.to_string())
}

#[cfg(test)]
mod tests {
    /// As a server of this build writes it, with the lines of the default hook.
    const TEXT: &str = "\
the rest of hunter2, which was cut in the middle
2026-12-25T03:07:19.006983Z  INFO phux_server: listening
2026-12-25T03:07:20.006983Z ERROR phux_server::telemetry::crash: server panic panic.location=src/a.rs:4:9 panic.message=panicked at src/a.rs:4:9:
byte index 2 is not a char boundary; it is inside 'é' (bytes 1..3) of `hé
12: hunter2
at hunter2` panic.backtrace=   0: std::backtrace::Backtrace::force_capture
   1: phux_core::screen::cut
             at ./src/a.rs:4:9

server panic (synchronous crash record) location=src/a.rs:4:9 message=panicked at src/a.rs:4:9:
byte index 2 is not a char boundary; it is inside 'é' (bytes 1..3) of `hé hunter2` backtrace=   0: phux_core::screen::cut

thread 'main' (7) panicked at src/a.rs:4:9:
byte index 2 is not a char boundary; it is inside 'é' (bytes 1..3) of `hé hunter2`
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
2026-12-25T03:07:21.006983Z  INFO phux_server: started
";

    #[test]
    fn a_panic_keeps_its_place_and_functions_and_loses_what_it_quotes() {
        let said = super::without(TEXT);
        assert!(!said.contains("hunter2"), "{said}");
        assert_eq!(said.matches("panicked at src/a.rs:4:9").count(), 3);
        let kind = "[message left out: is not a char boundary]";
        assert_eq!(said.matches(kind).count(), 3, "{said}");
        assert_eq!(said.matches("phux_core::screen::cut").count(), 2);
        assert!(said.contains("at ./src/a.rs:4:9"));
        assert!(said.contains(": listening") && said.contains(": started"));

        let trap = "blood client ended at 1.5Z: exited with status 101 (phux 1)\nhunter2\nblood trap: assert in f at a.blood:3: hunter2 is\nhunter2\nbacktrace:\n  #0 bphux.draw (0x1)\nblood client ended at 2.5Z: was stopped by signal 11 (phux 1)\nblood crash: SIGSEGV (signal 11) addr=0x0\nbacktrace:\n  #0 bphux.main (0x2)\n";
        let said = super::without(trap);
        assert!(!said.contains("hunter2"), "{said}");
        assert!(said.contains("trap: assert in f at a.blood:3\n") && said.contains("bphux.draw"));
        assert!(
            said.ends_with("addr=0x0\n  #0 bphux.main (0x2)\n"),
            "{said}"
        );

        let json = r#"{"timestamp":"t","fields":{"message":"server panic","panic.message":"index hunter2 out of bounds","panic.backtrace":"0: cut"}}"#;
        let said = super::without(json);
        assert!(
            !said.contains("hunter2") && said.contains("0: cut"),
            "{said}"
        );
        assert!(said.contains("[message left out: out of bounds]"));
    }
}
