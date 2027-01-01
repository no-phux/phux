//! What a script reads of a pane with `phux snapshot`.

use crate::common;

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn snapshot_reads_a_piped_spawn_selector_after_the_scrollback_flag() {
    let server = common::ServerGuard::builder("scrollback-selector")
        .seed_command("exec sleep 60")
        .start();
    let stdout = server.success(&["spawn", "--", "/bin/sleep", "60"]);
    let selector = stdout.strip_suffix('\n').expect("spawn writes one line");
    let pane: u32 = selector
        .strip_prefix('@')
        .expect("spawn writes a selector")
        .parse()
        .expect("spawn stdout contains only the selector");
    let screen = server.json(&["snapshot", "--scrollback", selector, "--json"]);
    assert_eq!(screen["pane"], pane);
}

/// A script reads the rows alone: no frame or footer on a pipe, `--tail N`
/// is N rows, and `--to-cursor` ends at the cursor instead of the blank rows
/// under it.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn piped_snapshot_prints_plain_rows_for_scripts() {
    let server = common::ServerGuard::builder("snapshot-plain")
        .seed_command("printf 'one\\ntwo\\nthree'; exec sleep 60")
        .start();
    server.success(&["wait", "--until", "three", "--timeout", "10", "work"]);

    let plain = server.success(&["snapshot", "work"]);
    assert!(plain.starts_with("one\ntwo\nthree\n"), "{plain:?}");
    assert!(
        !plain.contains('┌') && !plain.contains("pane="),
        "{plain:?}"
    );
    assert_eq!(
        server
            .success(&["snapshot", "--tail", "2", "work"])
            .lines()
            .count(),
        2
    );
    assert_eq!(
        server.success(&["snapshot", "--to-cursor", "work"]),
        "one\ntwo\nthree\n"
    );
    assert_eq!(
        server.success(&["snapshot", "--to-cursor", "--tail", "2", "work"]),
        "two\nthree\n"
    );
}
