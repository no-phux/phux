#[cfg(test)]
mod wait_tests {
    use phux_client::testkit::{ScriptSpec, spawn_serve_every};
    use phux_core::screen::{CellInfo, CellStyle, SemanticContent};

    use super::*;

    /// A shell that echoed `$ make | grep DONE` and printed three lines.
    fn screen() -> ScreenState {
        let lines = ["$ make | grep DONE", "test result: ok. 3 passed", "MARKER", "tail line"];
        ScreenState {
            pane: 1,
            cols: 40,
            rows: 4,
            lines: lines.map(str::to_owned).to_vec(),
            cells: Some(vec![CellInfo {
                col: 0,
                row: 0,
                semantic: Some(SemanticContent::Input),
                style: CellStyle::default(),
            }]),
            ..ScreenState::default()
        }
    }

    /// `phux_wait` against [`screen`], checking once (`timeout_secs: 0`).
    async fn wait(mut args: Value) -> Result<Value, ToolError> {
        let dir = tempfile::tempdir().unwrap_or_else(|err| panic!("temp dir: {err}"));
        let screen = screen();
        let (socket, server) = spawn_serve_every(dir.path(), move || ScriptSpec::new().screen(&screen));
        args["target"] = json!("@1");
        args["timeout_secs"] = json!(0);
        args["socket"] = json!(socket);
        let result = dispatch("phux_wait", &args).await;
        server.abort();
        result
    }

    async fn outcome(args: Value) -> String {
        let document = wait(args.clone()).await.unwrap_or_else(|err| panic!("{args}: {err}"));
        document["outcome"].as_str().unwrap_or_default().to_owned()
    }

    #[tokio::test]
    async fn regex_tail_and_output_only_scope_the_match_as_phux_wait_does() {
        for (args, want) in [
            // Defaults: the whole viewport, the echo included.
            (json!({ "until": "grep DONE" }), "met"),
            (json!({ "until": "MARKER" }), "met"),
            (json!({ "regex": r"^test result: (ok|FAILED)\. \d+ passed$" }), "met"),
            (json!({ "regex": r"^MARKER\s+tail" }), "timed_out"),
            (json!({ "until": "MARKER", "tail": 2 }), "met"),
            (json!({ "until": "MARKER", "tail": 1 }), "timed_out"),
            (json!({ "until": "grep DONE", "output_only": true }), "timed_out"),
            (json!({ "regex": "DONE$", "output_only": true }), "timed_out"),
            (json!({ "until": "3 passed", "output_only": true }), "met"),
            // `regex` wins over `idle_ms`, as `until` does.
            (json!({ "regex": "passed", "idle_ms": 60_000 }), "met"),
        ] {
            assert_eq!(outcome(args.clone()).await, want, "{args}");
        }
    }

    #[tokio::test]
    async fn a_bad_or_conflicting_regex_is_refused() {
        for (args, want) in [
            (json!({ "regex": "(" }), "invalid `regex`"),
            (json!({ "until": "a", "regex": "a" }), "`until` cannot be combined with `regex`"),
        ] {
            let Err(err) = wait(args.clone()).await else {
                panic!("{args} was not refused");
            };
            assert!(err.0.contains(want), "{args}: {err}");
        }
    }
}
