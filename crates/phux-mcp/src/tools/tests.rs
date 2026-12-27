#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_tool_is_run_only_with_the_arguments_it_has() {
        // `Some(message)` pins the refusal text exactly; `None` only requires
        // a refusal. Each case is refused before the CLI is discovered.
        let cases: [(&str, Value, Option<&str>); 6] = [
            // No `target`: detach addresses a session, not a pane.
            (
                "phux_detach",
                json!({ "confirm": true, "session": "work", "target": "@1" }),
                None,
            ),
            (
                "phux_paste",
                json!({ "target": "@1" }),
                Some("missing required argument `text`"),
            ),
            (
                "phux_paste",
                json!({ "target": "@1", "text": "x", "keys": ["a"] }),
                None,
            ),
            ("phux_insert_pane", json!({ "target": "@1" }), None),
            (
                "phux_agent_set",
                json!({ "target": "@1" }),
                Some("missing required argument `name`"),
            ),
            (
                "phux_agent_wait",
                json!({ "until": ["unknown"] }),
                Some(
                    "`until` must contain only: idle, working, blocked, done (got 'unknown'; \
                     'unknown' is a departure, not a waitable state)",
                ),
            ),
        ];
        for (tool, args, expected) in cases {
            let error = call_registered(tool, &args)
                .await
                .expect_err(&format!("{tool} {args} must be refused"));
            if let Some(expected) = expected {
                assert_eq!(error.0, expected, "{tool} {args}");
            }
        }
    }

    /// The five most-called tools refuse what their schema does not declare,
    /// by name: an unknown key, `null`, a wrongly typed value.
    #[tokio::test]
    async fn the_core_tools_refuse_undeclared_arguments_by_name() {
        for (tool, args, expected) in [
            ("phux_snapshot", json!({ "target": "@1", "bogus": 1 }), "unknown argument `bogus`"),
            ("phux_snapshot", json!({ "format": "png" }), "`format` must be one of: html, vt"),
            ("phux_snapshot", json!({ "scrollback": 1.5 }), "`scrollback` must be an integer at least 0"),
            (
                "phux_send_keys",
                json!({ "target": "@1", "keys": ["x"], "literal": true }),
                "unknown argument `literal`",
            ),
            (
                "phux_send_keys",
                json!({ "target": "@1", "keys": [] }),
                "`keys` must be a list of 1 to 4096 items, each a string of 1 to 1048576 bytes",
            ),
            (
                "phux_send_keys",
                json!({ "target": "@1", "keys": ["x", ""] }),
                "`keys` must be a list of 1 to 4096 items, each a string of 1 to 1048576 bytes",
            ),
            ("phux_wait", json!({ "target": "@1", "until_text": "x" }), "unknown argument `until_text`"),
            ("phux_wait", json!({ "timeout_secs": 2.5 }), "`timeout_secs` must be an integer at least 0"),
            ("phux_wait", json!({ "target": null }), "`target` must be a string of 1 to 4096 bytes"),
            ("phux_watch", json!({ "timeout": 5 }), "unknown argument `timeout`"),
            (
                "phux_ask",
                json!({ "target": "@1", "id": "q", "question": "ok?", "choices": ["yes"] }),
                "unknown argument `choices`",
            ),
            (
                "phux_ask",
                json!({ "target": "@1", "id": "q", "question": "ok?", "suggestions": vec!["x"; 17] }),
                "`suggestions` must be a list of at most 16 items, each a string of at most 512 bytes",
            ),
        ] {
            let error = call_registered(tool, &args)
                .await
                .expect_err(&format!("{tool} {args} must be refused"));
            assert_eq!(error.0, expected, "{tool} {args}");
        }
    }

    /// Each names the argument that is not one of the tool's.
    #[tokio::test]
    async fn typed_arguments_are_refused_naming_the_argument() {
        for (tool, args, named) in [
            ("phux_spawn", json!({ "retain_secs": 86_401 }), "`retain_secs`"),
            ("phux_spawn", json!({ "cwd": null }), "`cwd`"),
            ("phux_spawn", json!({ "command": [""] }), "`command`"),
            ("phux_spawn", json!({ "target": "@1", "ratio": 1.0 }), "`ratio`"),
            ("phux_signal", json!({ "target": "@1", "signal": "hup" }), "`signal`"),
            ("phux_tag", json!({ "action": "ls", "target": "@1", "x": 1 }), "`x`"),
            ("phux_rename", json!({ "session": "a" }), "`new_name`"),
            (
                "phux_move_pane",
                json!({ "source": "@1", "target": "@2", "direction": "up" }),
                "`direction`",
            ),
            ("phux_swap_pane", json!({ "first": "@1", "second": 2 }), "`second`"),
            (
                "phux_swap_pane",
                json!({ "first": "@1", "second": "@2", "direction": "vertical" }),
                "`direction`",
            ),
            ("phux_upload", json!({ "target": "@1", "path": "a", "timeout_secs": 0 }), "`timeout_secs`"),
        ] {
            let result = call_registered(tool, &args).await;
            assert!(
                matches!(&result, Err(why) if why.0.contains(named)),
                "{tool} {args}: {result:?}"
            );
        }
    }

    /// No program is looked for, let alone run.
    #[tokio::test]
    async fn an_unconfirmed_kill_signal_is_refused_first() {
        let args = json!({ "target": "@1", "signal": "kill" });
        let refused = dispatch("phux_signal", &args).await.unwrap_err();
        assert_eq!(refused.document()["error"]["code"], "confirmation_required");
    }
}
