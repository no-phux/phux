//! `PERF_CONTROL`: start and stop a span trace, switch heap accounting.
//!
//! A stopped trace is written as Chrome trace-event JSON under
//! `<state dir>/traces/`, the directory the server log lives in, and the
//! reply names the file: a trace can run to tens of megabytes, far past
//! what one frame carries.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_keeps_the_newest_server_traces_only() {
        let dir = std::env::temp_dir().join(format!("phux-trace-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        for name in [
            "server-100-1.json",
            "server-200-1.json",
            "server-300-1.json",
            "other.json",
        ] {
            std::fs::write(dir.join(name), "{}").unwrap_or_else(|e| panic!("{e}"));
        }
        prune_traces(&dir, 2);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{e}"))
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["other.json", "server-200-1.json", "server-300-1.json"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
