//! A held action in words a person decides on: "Close pane @4", not the
//! command's catalog name and its selector list.

use phux_protocol::text::quoted;

use super::Approval;

/// What a held action would do, as a verb and what it acts on:
/// `Close` and `pane @4`. [`HeldWords::line`] joins them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldWords {
    /// What happens, capitalized: "Close", "Interrupt", "Send TERM to".
    pub verb: String,
    /// What it happens to: "pane @4", "session 'work'", "the server".
    pub object: String,
}

impl HeldWords {
    /// The verb and its object as one line: "Close pane @4".
    #[must_use]
    pub fn line(&self) -> String {
        if self.object.is_empty() {
            self.verb.clone()
        } else {
            format!("{} {}", self.verb, self.object)
        }
    }
}

/// `approval` in words. A command with no words of its own reads as its
/// catalog name in sentence case ("Rename session").
#[must_use]
pub fn held_words(approval: &Approval) -> HeldWords {
    if let Some(says) = &approval.says {
        return HeldWords {
            verb: plain(says),
            object: String::new(),
        };
    }
    let sessions: Vec<_> = (approval.subjects.iter())
        .filter(|subject| subject.starts_with("session:"))
        .cloned()
        .collect();
    // An undoable close that ends a session also lists the panes in it.
    let object = if approval.method == "HOLD_CLOSE" && !sessions.is_empty() {
        objects(&sessions)
    } else {
        objects(&approval.subjects)
    };
    let verb = match approval.method.as_str() {
        "KILL_RESOURCE" | "KILL_RESOURCES" | "KILL_RESOURCE_IF" | "SESSION_KILL" | "HOLD_CLOSE" => {
            "Close".to_owned()
        }
        "SESSION_DELETE" => "Delete".to_owned(),
        "RESOURCE_REMOVE" => "Remove".to_owned(),
        "DETACH_CLIENTS" => "Detach everyone from".to_owned(),
        "SHUTDOWN" => {
            return HeldWords {
                verb: "Shut down".to_owned(),
                object: "the server".to_owned(),
            };
        }
        "SIGNAL_TERMINAL" => signal_verb(approval.signal.as_deref()),
        method => {
            // "Rename session" before "session 'work'" says session once.
            let words = method_words(method);
            let kind = object.split(' ').next().unwrap_or_default();
            match words.rsplit_once(' ') {
                Some((verb, last)) if !kind.is_empty() && last == kind => verb.to_owned(),
                _ => words,
            }
        }
    };
    HeldWords { verb, object }
}

/// `text` without control or bidi characters, which could rewrite the
/// line around it.
fn plain(text: &str) -> String {
    (text.chars())
        .filter(|&c| !c.is_control() && !phux_protocol::text::is_bidi_control(c))
        .collect()
}

/// A signal as what it does to the program in the pane.
fn signal_verb(signal: Option<&str>) -> String {
    match signal.map(str::to_ascii_lowercase).as_deref() {
        Some("interrupt" | "int" | "sigint") => "Interrupt".to_owned(),
        Some("freeze" | "stop" | "sigstop") => "Pause".to_owned(),
        Some("resume" | "cont" | "sigcont") => "Resume".to_owned(),
        Some("terminate") => "Ask to quit".to_owned(),
        Some("kill" | "sigkill") => "Force-quit".to_owned(),
        Some(_) => format!("Send {} to", plain(signal.unwrap_or_default())),
        None => "Signal".to_owned(),
    }
}

/// A catalog name in sentence case: `KILL_RESOURCE` is "Kill resource".
#[must_use]
pub fn method_words(method: &str) -> String {
    let lower = plain(method).replace('_', " ").to_lowercase();
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The subjects as a reader names them; more than three panes are counted.
fn objects(subjects: &[String]) -> String {
    const NAMED: usize = 3;
    let panes = subjects
        .iter()
        .filter(|s| s.starts_with("terminal:"))
        .count();
    if panes > NAMED && panes == subjects.len() {
        return format!("{panes} panes");
    }
    let named: Vec<String> = subjects.iter().map(|s| object(s)).collect();
    named.join(", ")
}

/// One registry selector in words: `terminal:4` is "pane @4",
/// `terminal:mini/4` is "pane mini/@4".
fn object(subject: &str) -> String {
    let Some((kind, name)) = subject.split_once(':') else {
        return match subject {
            "global" => "everything on this server".to_owned(),
            other => quoted(other),
        };
    };
    match kind {
        "terminal" => match name.rsplit_once('/') {
            Some((host, id)) => format!("pane {}/@{id}", quoted_host(host)),
            None => format!("pane @{name}"),
        },
        "session" => format!("session {}", quoted(name)),
        "resource" => format!("resource {}", quoted(name)),
        _ => quoted(subject),
    }
}

/// A host name as-is when it is plain, quoted when it is not.
fn quoted_host(host: &str) -> String {
    if host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        host.to_owned()
    } else {
        quoted(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(method: &str, signal: Option<&str>, subjects: &[&str]) -> Approval {
        Approval {
            id: "0".repeat(32),
            requester: super::super::Requester {
                client: 7,
                credential_id: None,
                client_name: None,
            },
            method: method.to_owned(),
            signal: signal.map(str::to_owned),
            subjects: subjects.iter().map(|s| (*s).to_owned()).collect(),
            says: None,
            sent: None,
            credential: None,
            requested_at_ms: 0,
            expires_at_ms: 0,
        }
    }

    #[test]
    fn a_held_action_says_what_it_does_to_what() {
        let line = |m, s, subjects: &[&str]| held_words(&held(m, s, subjects)).line();
        assert_eq!(
            line("KILL_RESOURCE", None, &["terminal:4"]),
            "Close pane @4"
        );
        assert_eq!(
            line("SIGNAL_TERMINAL", Some("TERM"), &["terminal:4"]),
            "Send TERM to pane @4"
        );
        assert_eq!(
            line("SIGNAL_TERMINAL", Some("interrupt"), &["terminal:mini/2"]),
            "Interrupt pane mini/@2"
        );
        assert_eq!(
            line("SESSION_KILL", None, &["session:work"]),
            "Close session 'work'"
        );
        assert_eq!(
            line("HOLD_CLOSE", None, &["session:work", "terminal:1"]),
            "Close session 'work'"
        );
        assert_eq!(line("HOLD_CLOSE", None, &["terminal:1"]), "Close pane @1");
        assert_eq!(line("SHUTDOWN", None, &["global"]), "Shut down the server");
        assert_eq!(
            line(
                "KILL_RESOURCES",
                None,
                &["terminal:1", "terminal:2", "terminal:3", "terminal:5"]
            ),
            "Close 4 panes"
        );
        assert_eq!(
            line("RENAME_SESSION", None, &["session:a\u{202e}b"]),
            "Rename session 'a\\u{202e}b'"
        );
        assert_eq!(
            line("SIGNAL_TERMINAL", Some("HUP\n"), &["terminal:4"]),
            "Send HUP to pane @4"
        );
        assert_eq!(method_words(""), "");
    }
}
