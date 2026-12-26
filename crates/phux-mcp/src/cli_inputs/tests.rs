use serde_json::{Value, json};

use super::{argv, strict};

/// The shapes the converted tools rely on: a positional behind `--`
/// even when it starts with `-`, a string `command` as one word, a
/// renamed flag, a boolean flag only when set, a subcommand from
/// `action`, and no `--json` for a plain tool.
#[test]
fn argv_is_built_from_the_cli_spec() {
    let cases = [
        (
            "phux_run",
            json!({ "target": "-x", "command": "cargo test", "timeout_secs": 600, "force": true, "socket": "/s" }),
            vec![
                "run",
                "--force",
                "--timeout",
                "600",
                "--json",
                "--socket",
                "/s",
                "--",
                "-x",
                "cargo test",
            ],
        ),
        (
            "phux_new",
            json!({ "name": "w", "lifetime": true, "command": ["htop", "-d"], "cwd": "/w", "idempotency_key": "k" }),
            vec![
                "new",
                "--cwd",
                "/w",
                "--ephemeral",
                "--idempotency-key",
                "k",
                "--session",
                "w",
                "--json",
                "--",
                "htop",
                "-d",
            ],
        ),
        (
            "phux_new",
            json!({ "name": "w", "lifetime": false }),
            vec!["new", "--session", "w", "--json"],
        ),
        (
            "phux_archive",
            json!({ "action": "export" }),
            vec!["archive", "export"],
        ),
        (
            "phux_perf_trace",
            json!({ "seconds": 5.0 }),
            vec!["perf", "trace", "--seconds", "5", "--json"],
        ),
        ("phux_status", json!({}), vec!["status", "--json"]),
    ];
    for (tool, args, expected) in cases {
        assert_eq!(argv(tool, &args), expected, "{tool} {args}");
    }
}

/// A value its property does not admit is refused before anything runs.
#[test]
fn strict_checks_values_against_the_schema() {
    let run = crate::tools::run_schema();
    assert!(strict(&json!({ "target": "@1", "command": "true" }), &run).is_ok());
    for args in [
        json!({ "target": "@1", "command": "" }),
        json!({ "target": "@1", "command": ["true"] }),
        json!({ "target": "@1", "command": "true", "timeout_secs": 0 }),
        json!({ "target": "@1", "command": "true", "timeout_secs": 1.5 }),
        json!({ "target": "@1", "command": "true", "force": "yes" }),
    ] {
        assert!(strict(&args, &run).is_err(), "{args}");
    }
    let new = crate::tools::new_schema();
    assert!(strict(&json!({ "name": "w", "lifetime": "forever" }), &new).is_err());
    assert!(strict(&json!({ "name": "w", "idempotency_key": "k" }), &new).is_err());
}

/// A refusal words the common rules, and shows any other as its schema.
#[test]
fn a_refusal_words_the_rule() {
    let property = |rule: Value| json!({ "inputSchema": { "properties": { "a": rule } } });
    for (rule, value, message) in [
        (
            json!({ "type": "integer", "minimum": 0, "maximum": 86400, "description": "d" }),
            json!(86401),
            "`a` must be an integer from 0 to 86400",
        ),
        (
            json!({ "type": "integer", "minimum": 1 }),
            json!(0),
            "`a` must be an integer at least 1",
        ),
        (
            json!({ "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1 }),
            json!(1.0),
            "`a` must be a number greater than 0 and less than 1",
        ),
        (
            json!({ "type": "string", "enum": ["ls", "add"] }),
            json!("rm"),
            "`a` must be one of: ls, add",
        ),
        (
            json!({ "type": "string", "minLength": 1, "maxLength": 4096 }),
            Value::Null,
            "`a` must be a string of 1 to 4096 bytes",
        ),
        (
            json!({ "type": "array", "maxItems": 64, "items": { "type": "string", "maxLength": 8 } }),
            json!(vec!["x"; 65]),
            "`a` must be a list of at most 64 items, each a string of at most 8 bytes",
        ),
        (
            json!({ "type": "boolean" }),
            json!(1),
            "`a` must be a boolean",
        ),
        (
            // Sorted keys, so the text holds with or without
            // `preserve_order`.
            json!({ "pattern": "^x$", "type": "string" }),
            json!(1),
            r#"`a` must match {"pattern":"^x$","type":"string"}"#,
        ),
    ] {
        let err = strict(&json!({ "a": value }), &property(rule)).unwrap_err();
        assert_eq!(err.0, message);
    }
}
