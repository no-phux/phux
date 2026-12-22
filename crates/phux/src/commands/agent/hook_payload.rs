//! `phux agent hook-payload`: the Claude shim's stdin reader.
//!
//! The generated `/bin/sh` wrapper (`shim.rs`) has no JSON parser, so it
//! pipes Claude Code's hook payload here and reads back one line of
//! whitespace-separated tokens in a fixed order:
//!
//! ```text
//! <session_id> <hook_event_name> <tool_name> <notification_type> <prompt_chars> <reason> <source>
//! ```
//!
//! Every field is reduced to `[A-Za-z0-9._:@/+-]`, capped at
//! [`MAX_FIELD_CHARS`], and printed as `-` when absent, so `set -- $line`
//! can never split, glob, or quote-break. Conversation text is never
//! printed. Never fails: a malformed payload prints the all-absent line and
//! exits 0, so a hook never breaks Claude.

use std::io::{Read as _, Write as _};
use std::process::ExitCode;

/// Longest token printed for any string field. Claude session ids are UUIDs
/// (36 chars); MCP tool names are `mcp__<server>__<tool>` and fit comfortably.
const MAX_FIELD_CHARS: usize = 128;

/// Largest payload read before giving up and printing the absent line
/// (generous: a `PostToolUse` payload carries the whole `tool_response`).
const MAX_PAYLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Placeholder for an absent field.
const ABSENT: &str = "-";

pub(super) fn run() -> ExitCode {
    let mut raw = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_PAYLOAD_BYTES)
        .read_to_end(&mut raw);
    let line = match read {
        Ok(_) => render_line(&raw),
        Err(_) => absent_line(),
    };
    let mut out = std::io::stdout().lock();
    // A closed stdout (the wrapper gave up) is not this helper's problem.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
    ExitCode::SUCCESS
}

/// The wrapper-facing line for one raw payload. Pure, so the field extraction
/// and the sanitizer are pinned without a process.
fn render_line(raw: &[u8]) -> String {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(raw) else {
        return absent_line();
    };
    let field = |key: &str| sanitize(value.get(key).and_then(serde_json::Value::as_str));
    let prompt_chars = value
        .get("prompt")
        .and_then(serde_json::Value::as_str)
        .map_or(0, |prompt| prompt.chars().count());
    [
        field("session_id"),
        field("hook_event_name"),
        field("tool_name"),
        field("notification_type"),
        prompt_chars.to_string(),
        field("reason"),
        field("source"),
    ]
    .join(" ")
}

fn absent_line() -> String {
    [ABSENT, ABSENT, ABSENT, ABSENT, "0", ABSENT, ABSENT].join(" ")
}

/// Reduce a payload string to one shell-safe, JSON-safe token, or `-`.
fn sanitize(value: Option<&str>) -> String {
    let Some(value) = value else {
        return ABSENT.to_owned();
    };
    let token: String = value
        .chars()
        .take(MAX_FIELD_CHARS)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '/' | '+' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if token.is_empty() {
        ABSENT.to_owned()
    } else {
        token
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_FIELD_CHARS, absent_line, render_line, sanitize};

    /// The seven fields, in order, from a realistic `PreToolUse` payload —
    /// and the payload's `tool_input` never reaches the line.
    #[test]
    fn extracts_the_wrapper_fields_in_fixed_order() {
        let payload = serde_json::json!({
            "session_id": "0d6f1c2e-4b1a-4e9f-9c1d-2a3b4c5d6e7f",
            "hook_event_name": "PreToolUse",
            "transcript_path": "/home/u/.claude/projects/x/transcript.jsonl",
            "cwd": "/home/u/project",
            "tool_name": "Bash",
            "tool_input": { "command": "rm -rf /tmp/SECRET-MARKER" },
            "tool_use_id": "toolu_01"
        });
        let line = render_line(payload.to_string().as_bytes());
        assert_eq!(
            line,
            "0d6f1c2e-4b1a-4e9f-9c1d-2a3b4c5d6e7f PreToolUse Bash - 0 - -"
        );
        assert!(!line.contains("SECRET"));
        assert!(!line.contains("transcript"));
    }

    /// The prompt is reported as a character count only — never its text —
    /// and the count is in characters, not bytes.
    #[test]
    fn prompt_is_reduced_to_a_character_count() {
        let payload = serde_json::json!({
            "session_id": "s1",
            "hook_event_name": "UserPromptSubmit",
            "prompt": "héllo SECRET-MARKER"
        });
        let line = render_line(payload.to_string().as_bytes());
        assert_eq!(line, "s1 UserPromptSubmit - - 19 - -");
        assert!(!line.contains("SECRET"));
    }

    #[test]
    fn notification_type_reason_and_source_ride_their_own_slots() {
        let notification = serde_json::json!({
            "session_id": "s1",
            "hook_event_name": "Notification",
            "notification_type": "permission_prompt",
            "message": "Claude wants to run: npm install"
        });
        assert_eq!(
            render_line(notification.to_string().as_bytes()),
            "s1 Notification - permission_prompt 0 - -"
        );
        let end = serde_json::json!({
            "session_id": "s1",
            "hook_event_name": "SessionEnd",
            "reason": "prompt_input_exit"
        });
        assert_eq!(
            render_line(end.to_string().as_bytes()),
            "s1 SessionEnd - - 0 prompt_input_exit -"
        );
        let start = serde_json::json!({
            "session_id": "s1",
            "hook_event_name": "SessionStart",
            "source": "compact"
        });
        assert_eq!(
            render_line(start.to_string().as_bytes()),
            "s1 SessionStart - - 0 - compact"
        );
    }

    /// Grok sends camelCase keys plus Claude's `snake_case` aliases, so its
    /// idle and permission notifications read like Claude's.
    #[test]
    fn grok_notifications_read_through_the_snake_case_aliases() {
        for kind in ["idle_prompt", "permission_prompt"] {
            let notification = serde_json::json!({
                "sessionId": "s1",
                "session_id": "s1",
                "hookEventName": "notification",
                "hook_event_name": "Notification",
                "notificationType": kind,
                "notification_type": kind,
                "message": "Waiting for your next prompt"
            });
            assert_eq!(
                render_line(notification.to_string().as_bytes()),
                format!("s1 Notification - {kind} 0 - -")
            );
        }
    }

    /// Malformed, empty, and non-object payloads all print the absent line
    /// rather than failing: a hook must never break Claude.
    #[test]
    fn unparseable_payloads_print_the_absent_line() {
        assert_eq!(render_line(b""), absent_line());
        assert_eq!(render_line(b"not json"), absent_line());
        assert_eq!(render_line(b"[1,2,3]"), absent_line());
        assert_eq!(render_line(b"{\"session_id\": 42}"), absent_line());
        assert_eq!(absent_line(), "- - - - 0 - -");
    }

    #[test]
    fn sanitizer_leaves_only_shell_and_json_safe_tokens() {
        assert_eq!(sanitize(Some("mcp__phux__phux_ls")), "mcp__phux__phux_ls");
        assert_eq!(
            sanitize(Some("a b\"c'd$e`f\\g*h?i[j]k\nl")),
            "a_b_c_d_e_f_g_h_i_j_k_l"
        );
        assert_eq!(sanitize(Some("")), "-");
        assert_eq!(sanitize(None), "-");
        let long = "x".repeat(MAX_FIELD_CHARS + 50);
        assert_eq!(sanitize(Some(&long)).len(), MAX_FIELD_CHARS);
        let tricky = sanitize(Some("é→ü"));
        assert!(tricky.is_ascii(), "{tricky}");
    }
}
