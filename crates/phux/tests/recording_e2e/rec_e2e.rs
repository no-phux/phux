//! `phux rec`: the headless recorder, the offline `--from`
//! renderer, and the observer guarantee. The render test reads the committed
//! `docs/assets/recording-demo.cast`, so a corrupt asset fails here.
//! `rec_does_not_resize_the_recorded_pane` parks the pane at a non-default
//! size first, or the assertion would pass vacuously.

use crate::common;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::ServerGuard;
use phux_record::cast::{EventCode, read_cast};

const SESSION: &str = "work";

const POLL: Duration = Duration::from_millis(50);

fn demo_cast() -> PathBuf {
    crate::runner::manifest_dir().join("../../docs/assets/recording-demo.cast")
}

impl ServerGuard {
    /// The recorded pane's current grid, read through the side-effect-free
    /// `snapshot` path (which, unlike `--rendered`, never attaches).
    fn pane_size(&self) -> (u64, u64) {
        let snapshot = self.json(&["snapshot", "--json", SESSION]);
        (
            snapshot["cols"].as_u64().expect("snapshot cols"),
            snapshot["rows"].as_u64().expect("snapshot rows"),
        )
    }
}

fn read_bytes(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .unwrap_or_else(|err| panic!("open {}: {err}", path.display()))
        .read_to_end(&mut bytes)
        .expect("read output");
    bytes
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn rec_records_a_live_pane_to_a_playable_cast() {
    let server = ServerGuard::start("rec");
    // Output files live here; only the socket needs the short path.
    let dir = tempfile::tempdir().expect("create temp dir for outputs");
    let out = dir.path().join("live.cast");
    let (cols, rows) = server.pane_size();

    // Keep writing the marker while the recorder lives: its window opens
    // only once the subscription is up, so no single write is a safe bet.
    let mut recorder = server
        .cmd(&[
            "rec",
            SESSION,
            "-o",
            out.to_str().expect("UTF-8 out"),
            "--duration",
            "1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn live recorder");
    loop {
        if recorder.try_wait().expect("poll live recorder").is_some() {
            break;
        }
        server.success(&["send-keys", SESSION, "echo REC_E2E_LIVE_MARKER", "Enter"]);
        std::thread::sleep(POLL);
    }
    let output = recorder.wait_with_output().expect("collect live recorder");
    assert!(
        output.status.success(),
        "live recorder exited {:?}; stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let file = std::fs::File::open(&out).expect("open recorded cast");
    let (header, events) =
        read_cast(std::io::BufReader::new(file)).expect("the recorded cast must parse");
    assert_eq!(
        (u64::from(header.cols), u64::from(header.rows)),
        (cols, rows)
    );
    assert!(
        events
            .iter()
            .any(|event| event.code == EventCode::Output
                && event.data.contains("REC_E2E_LIVE_MARKER")),
        "text produced while the recorder was alive must appear in an output event; got {} events",
        events.len()
    );
    assert!(events.iter().all(|event| event.code != EventCode::Input));
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn rec_does_not_resize_the_recorded_pane() {
    let server = ServerGuard::start("rec");
    // Off the 80x24 no-TTY default, or an errant ATTACH would be a no-op.
    server.success(&["resize", SESSION, "120x40"]);
    let before = server.pane_size();
    assert_ne!(before, (80, 24));

    // Output files live here; only the socket needs the short path.
    let dir = tempfile::tempdir().expect("create temp dir for outputs");
    let out = dir.path().join("observer.cast");
    let started = Instant::now();
    server.success(&[
        "rec",
        SESSION,
        "-o",
        out.to_str().expect("UTF-8 out"),
        "--duration",
        "1",
    ]);
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_millis(900)..Duration::from_secs(4)).contains(&elapsed),
        "`--duration 1` took {elapsed:?}"
    );
    assert!(out.exists());

    let after = server.pane_size();
    assert_eq!(
        after, before,
        "`phux rec` resized the pane from {before:?} to {after:?}: the recorder \
         must use ATTACH_RESOURCE, never ATTACH or ViewportResize, or it \
         shrinks a human's live panes to 80x24"
    );
}

/// A `phux rec` of the pane that runs until it is interrupted, and where it
/// writes.
struct Recorder {
    child: std::process::Child,
    out: PathBuf,
}

impl Recorder {
    fn start(server: &ServerGuard, dir: &Path, name: &str) -> Self {
        let out = dir.join(name);
        let child = server
            .cmd(&["rec", SESSION, "-o", out.to_str().expect("UTF-8 out")])
            .env("PHUX_REC_MARK_DIR", dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn live recorder");
        Self { child, out }
    }

    /// Ends it as Ctrl-C does, and reads the marks it kept.
    fn marks(mut self) -> Vec<String> {
        common::signal(self.child.id(), libc::SIGINT).expect("interrupt the recorder");
        let status = self.child.wait().expect("wait for the recorder");
        assert!(status.success(), "{status:?}");
        let file = std::fs::File::open(&self.out).expect("open recorded cast");
        let (_, events) = read_cast(std::io::BufReader::new(file)).expect("a cast");
        let marks = events.into_iter().filter(|e| e.code == EventCode::Marker);
        marks.map(|event| event.data).collect()
    }
}

/// `phux rec mark LABEL` for the recorders that listen in `dir`.
fn mark(server: &ServerGuard, dir: &Path, label: &str) -> std::process::Output {
    let mut command = server.cmd(&["rec", "mark", label]);
    command.env("PHUX_REC_MARK_DIR", dir);
    command.output().expect("run phux rec mark")
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn every_recording_of_a_pane_takes_the_marks_of_its_time() {
    let server = ServerGuard::start("rec");
    let dir = tempfile::tempdir().expect("create temp dir for outputs");
    let none = mark(&server, dir.path(), "early");
    assert_eq!(none.status.code(), Some(1), "{none:?}");
    let said = String::from_utf8_lossy(&none.stderr).into_owned();
    assert!(said.contains("no live recording to mark"), "{said}");

    let first = Recorder::start(&server, dir.path(), "first.cast");
    let taken = common::eventually(Duration::from_secs(10), || {
        mark(&server, dir.path(), "one").status.success()
    });
    assert!(taken, "a recording in progress took no mark");
    let second = Recorder::start(&server, dir.path(), "second.cast");
    let both = common::eventually(Duration::from_secs(10), || {
        let listening = std::fs::read_dir(dir.path()).expect("read directory");
        let inboxes = listening.flatten().map(|entry| entry.path());
        inboxes
            .filter(|path| path.extension().is_some_and(|e| e == "marks"))
            .count()
            == 2
    });
    assert!(both, "the second recording never listened");
    let two = mark(&server, dir.path(), "two");
    let said = String::from_utf8_lossy(&two.stdout).into_owned();
    assert!(said.contains("marked 2 recordings"), "{said}");
    assert_eq!(second.marks(), ["two"]);
    assert_eq!(first.marks(), ["one", "two"]);
    assert_eq!(mark(&server, dir.path(), "late").status.code(), Some(1));
}

#[test]
#[ignore = "renders the committed demo asset; grouped with the rest of the rec lane."]
fn rec_from_cast_renders_a_gif_and_emits_one_json_object() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = dir.path().join("demo.gif");
    let output = common::phux_cmd(crate::runner::phux_bin())
        .arg("rec")
        .arg("--from")
        .arg(demo_cast())
        .arg("-o")
        .arg(&out)
        .arg("--json")
        .args(["--fps", "10"])
        .stdin(Stdio::null())
        .output()
        .expect("run phux rec --from --json");
    assert!(output.status.success());

    // Exactly one one-line object: consumers pipe it into `jq`.
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 stdout");
    let values: Vec<serde_json::Value> = serde_json::Deserializer::from_str(&stdout)
        .into_iter::<serde_json::Value>()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|err| panic!("stdout is not a JSON stream: {err}: {stdout:?}"));
    assert_eq!(
        values.len(),
        1,
        "stdout must be exactly one object; got {}: {stdout:?}",
        values.len()
    );
    let result = &values[0];
    assert!(
        result.is_object(),
        "the result must be an object, not a bare scalar: {stdout:?}"
    );
    assert_eq!(
        stdout.trim_end_matches('\n').lines().count(),
        1,
        "the object must be one line, so `read -r` and `jq -c` both work: {stdout:?}"
    );
    for key in [
        "path",
        "format",
        "bytes",
        "frames",
        "cols",
        "rows",
        "truncated",
    ] {
        assert!(
            result.get(key).is_some(),
            "the result contract is missing `{key}`: {stdout:?}"
        );
    }

    assert_eq!(result["format"], "gif");
    assert_eq!(
        result["truncated"], false,
        "the demo asset must render whole under the default byte cap: {result}"
    );
    assert!(
        result["frames"].as_u64().expect("frames") > 0,
        "a GIF with no frames is not an animation: {result}"
    );

    let bytes = read_bytes(&out);
    assert_eq!(&bytes[..6], b"GIF89a");
    assert!(
        bytes.len() > 1024,
        "a {}-byte GIF is a header and not a recording",
        bytes.len()
    );
    assert_eq!(bytes.last(), Some(&0x3b));
}
