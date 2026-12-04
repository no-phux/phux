use super::*;

fn sh(script: &str, interval: Duration) -> ExecCommand {
    ExecCommand::new(
        vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()],
        interval,
    )
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}

#[test]
fn a_run_shows_the_first_line_even_on_a_nonzero_exit() {
    let second = Duration::from_secs(1);
    assert_eq!(
        block_on(run_once(&sh("printf 'BAT 87%%\\r\\nmore\\n'", second))).as_deref(),
        Some("BAT 87%")
    );
    assert_eq!(
        block_on(run_once(&sh("printf degraded; exit 3", second))).as_deref(),
        Some("degraded")
    );
    assert_eq!(
        block_on(run_once(&sh("true", second))).as_deref(),
        Some(""),
        "a silent run shows nothing"
    );
}

#[test]
fn a_failed_or_timed_out_run_keeps_the_last_output() {
    let missing = ExecCommand::new(vec!["/nonexistent/phux-widget".to_owned()], MIN_INTERVAL);
    assert_eq!(block_on(run_once(&missing)), None);
    assert_eq!(block_on(run_once(&sh("sleep 5", MIN_INTERVAL))), None);
}

#[test]
fn a_run_reads_one_bounded_line_and_drains_the_rest() {
    // Far more than a pipe buffer, on one line and after it: the run still
    // completes, and only the first line's head is kept.
    let script = "head -c 200000 /dev/zero | tr '\\0' x; echo; head -c 200000 /dev/zero";
    let line = block_on(run_once(&sh(script, Duration::from_secs(5)))).expect("a line");
    assert_eq!(line.len(), MAX_LINE_BYTES);
    assert!(line.bytes().all(|b| b == b'x'));
}

#[test]
fn cadence_is_floored_and_a_run_capped() {
    let fast = sh("true", Duration::from_millis(100));
    assert_eq!(fast.interval, MIN_INTERVAL);
    assert_eq!(fast.timeout(), MIN_INTERVAL);
    let slow = sh("true", Duration::from_secs(300));
    assert_eq!(slow.timeout(), MAX_RUN_TIMEOUT);
}

#[test]
fn a_runner_delivers_lines_and_stops_on_drop() {
    let (send, receive) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let runner = Runner::spawn(
        vec![
            sh("printf one", MIN_INTERVAL),
            sh("printf two", MIN_INTERVAL),
        ],
        move |index, line| {
            let _ = send.lock().expect("sender").send((index, line));
        },
    )
    .expect("runner");
    let mut got: Vec<(usize, String)> = (0..2)
        .map(|_| {
            receive
                .recv_timeout(Duration::from_secs(5))
                .expect("a line")
        })
        .collect();
    got.sort();
    assert_eq!(got, [(0, "one".to_owned()), (1, "two".to_owned())]);
    drop(runner);
    // Once stopped, the runtime and its callback are gone: the channel closes.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match receive.recv_timeout(Duration::from_millis(100)) {
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            _ if std::time::Instant::now() > deadline => panic!("the runner kept running"),
            _ => {}
        }
    }
}

#[test]
fn sgr_styles_and_every_other_escape_is_dropped() {
    let chars = parse_ansi_line("\u{1b}[1;31mA\u{1b}[0mB");
    assert_eq!(chars[0].ch, 'A');
    let style = chars[0].style.as_ref().expect("styled");
    assert!(style.bold);
    assert_eq!(style.fg.as_deref(), Some("1"));
    assert_eq!(chars[1].style, None);
    assert_eq!(
        strip_escapes("\u{1b}[2Ka\u{1b}]0;title\u{7}b\u{1b}(Bc\td\u{1b}]8;;x\u{1b}\\e"),
        "abcde"
    );
    assert_eq!(strip_escapes("x\u{1b}[1mA\u{1b}[31"), "xA");
    assert_eq!(plain_text("  \u{1b}[32mok\u{1b}[0m\t "), "ok");
    assert_eq!(
        plain_text(&"y".repeat(MAX_TEXT_CHARS + 9)).chars().count(),
        MAX_TEXT_CHARS
    );
}

fn manifest(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("config.toml"),
        "[[plugins]]\nmanifest = 'phux-plugin.toml'\n",
    )
    .expect("config");
    std::fs::write(
        dir.path().join("phux-plugin.toml"),
        format!(
            "id = \"test.surfaces\"\nname = \"S\"\nversion = \"0.1.0\"\nmin_phux_version = \"0.0.2\"\n{body}"
        ),
    )
    .expect("manifest");
    let config = dir.path().join("config.toml");
    (dir, config)
}

#[test]
fn configured_surfaces_read_sections_and_widgets_dropping_invalid_ones() {
    let (_dir, config) = manifest(
        r#"
[[sidebar]]
id = "titles"
title = "Titles"
format = "{title}"

[[widgets]]
id = "battery"
slot = "left"
kind = "exec"
command = ["battery", "--percent"]
interval = "30s"
parse-ansi = false

[[widgets]]
id = "label"
kind = "text"
value = "hi"
style = { bold = true }

[[widgets]]
id = "clock"
kind = "time"

[[widgets]]
id = "broken"
kind = "exec"
"#,
    );
    let surfaces = configured_surfaces(&config).expect("surfaces");
    assert_eq!(surfaces.sidebar.len(), 1);
    assert_eq!(surfaces.sidebar[0].title, "Titles");
    let kinds: Vec<_> = surfaces
        .widgets
        .iter()
        .map(|w| (w.id.as_str(), w.slot, w.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (
                "battery",
                PluginWidgetSlot::Left,
                WidgetKind::Exec {
                    command: ExecCommand::new(
                        vec!["battery".to_owned(), "--percent".to_owned()],
                        Duration::from_secs(30)
                    ),
                    parse_ansi: false,
                }
            ),
            (
                "label",
                PluginWidgetSlot::Right,
                WidgetKind::Text("hi".to_owned())
            ),
            (
                "clock",
                PluginWidgetSlot::Right,
                WidgetKind::Other("time".to_owned())
            ),
        ]
    );
}
