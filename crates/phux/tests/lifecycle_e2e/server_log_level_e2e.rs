use std::fs::File;
use std::time::Duration;

use crate::common::ServerGuard;

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn server_log_level_controls_command_span_output() {
    let dir = tempfile::tempdir().expect("test log directory");
    let path = dir.path().join("stderr.jsonl");
    for (args, expected) in [
        (&[][..], None),
        (&["--log-level", "debug"][..], Some("DEBUG")),
    ] {
        let mut server = ServerGuard::builder("log-level")
            .seed_command("exec sleep 60")
            .env("PHUX_LOG_FORMAT", "json")
            .start_with(|cmd| {
                cmd.stderr(File::create(&path).expect("server log"));
                if args.is_empty() {
                    cmd.env_remove("RUST_LOG");
                } else {
                    cmd.env("RUST_LOG", "off").args(args);
                }
            });
        server.success(&["ls"]);
        if expected.is_some() {
            assert!(crate::common::eventually(Duration::from_secs(15), || {
                std::fs::read_to_string(&path).is_ok_and(|log| {
                    log.lines().any(|line| {
                        line.contains("\"message\":\"close\"")
                            && line.contains("\"name\":\"handle_command\"")
                    })
                })
            }));
        }
        crate::common::terminate(server.pid());
        assert!(server.wait_for_exit(Duration::from_secs(15)).is_some());

        let log = std::fs::read_to_string(&path).expect("read server log");
        let rows: Vec<serde_json::Value> = log
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        assert!(
            rows.iter()
                .any(|row| row["fields"]["message"] == "phux server started"),
            "{log}"
        );
        let command_close = rows.iter().find(|row| {
            row["span"]["name"] == "handle_command" && row["fields"]["message"] == "close"
        });
        assert_eq!(
            command_close.and_then(|row| row["level"].as_str()),
            expected,
            "{log}"
        );
    }
}
