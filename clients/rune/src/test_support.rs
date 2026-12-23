//! Application fixtures: isolated preferences and real embedded clients.
//! Feature tests do not depend on renderer benchmarks or installed services.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use phux_client_runtime::Client;
use phux_protocol::wire::frame::FrameKind;
use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::launch::Resolved;

pub(crate) mod a11y;
pub(crate) mod arranged;
pub(crate) mod drive;
pub(crate) mod live;
mod review;
pub(crate) mod scene;
mod script;
pub(crate) mod server;
pub(crate) mod snap;
pub(crate) mod terminal;
pub(crate) mod ui_cycle;
pub(crate) mod visual;

pub(crate) use script::script;

thread_local! {
    pub(crate) static QUESTION_TIME: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The pixel scale every fixture window paints at.
pub(crate) const SCALE: f32 = 2.0;
/// The fixture window, in points.
pub(crate) const SIZE: (f32, f32) = (1100.0, 720.0);
/// The galleries' desktop window, in points: room for the sidebar, a split
/// and an overlay at once.
pub(crate) const GALLERY: (f32, f32) = (1280.0, 800.0);
/// The galleries' phone, in points.
pub(crate) const PHONE: (f32, f32) = (393.0, 852.0);

/// The test process's one headless GPU: a device per test, built some
/// seventy times over, costs more than the frames it paints.
pub(crate) fn gpu() -> &'static rune::render::Gpu {
    static GPU: std::sync::OnceLock<rune::render::Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(rune::render::Gpu::headless)
}

/// Shape fixtures with the same embedded fonts and family slots as `AppSpec`.
pub(crate) fn runtime<S: 'static>(
    state: S,
    view: fn(&S, &mut rune::Cx<S>) -> rune::El,
    viewport: (f32, f32),
    env: rune::Env,
) -> Runtime<S> {
    Runtime::with_text(
        state,
        view,
        viewport,
        env,
        rune::text::TextSystem::new(crate::grid::FONTS, crate::grid::FAMILIES),
    )
}

/// Play `rt` for `seconds`, a 60 Hz frame at a time, with no input.
pub(crate) fn play<S: 'static>(rt: &mut Runtime<S>, seconds: f64) {
    for _ in 0..crate::num::sat_u32((seconds * 60.0).ceil()) {
        rt.frame(1.0 / 60.0);
    }
}

/// [`play`] from the window's clock `at`, each frame followed by what its
/// poll does with the clock: the waits Reduce Motion times are retired
/// once due (`ui::delay`). The clock it reached.
pub(crate) fn play_polled(rt: &mut Runtime<Desk>, at: f64, seconds: f64) -> f64 {
    let mut clock = at;
    for _ in 0..crate::num::sat_u32((seconds * 60.0).ceil()) {
        rt.frame(1.0 / 60.0);
        clock += 1.0 / 60.0;
        rt.update_if(|d, _| {
            d.set_clock(clock);
            d.waits.tend(clock)
        });
    }
    clock
}

/// The app's own view of `desk`, dark, in `viewport` at `scale`.
pub(crate) fn app(desk: Desk, viewport: (f32, f32), scale: f32) -> Runtime<Desk> {
    runtime(desk, crate::ui::view, viewport, Env::new(true, scale))
}

#[test]
fn runtime_shapes_with_the_app_families_and_embedded_inter() {
    let style = crate::ui::tokens_for(false, None).ty.body;
    let mut rt = runtime(
        style,
        |style, _| rune::text("Inter").font(*style),
        (320.0, 240.0),
        Env::new(false, 1.0),
    );
    assert_eq!(rt.text.families(), crate::grid::FAMILIES);
    let layout = rt.text.layout_rich("Inter", &[], style, 1.0, None);
    let line = layout.lines().next().expect("one line");
    let run = line.runs().next().expect("one Inter run");
    assert!(
        run.font().blob.data() == crate::grid::FONTS[0],
        "the sans slot uses the app's embedded Inter"
    );
    assert!(
        run.clusters()
            .flat_map(rune::text::ClusterView::glyphs)
            .all(|glyph| glyph.id != 0),
        "Inter shapes real glyphs, not missing-glyph boxes"
    );
    assert!(layout.width() > 0.0);
}

/// Exercise production preference-opening factories in a private child process.
/// `full_test_name` is the exact libtest name, without the crate prefix.
/// Call before constructing any fixture; the parent never changes its environment.
#[expect(
    clippy::print_stdout,
    reason = "the parent test process reads this done line"
)]
pub(crate) fn isolated_preferences(full_test_name: &str, body: impl FnOnce()) {
    const CHILD: &str = "RUNE_TEST_PRIVATE_PREFERENCES";
    const DONE: &str = "private preferences body completed:";
    if std::env::var_os(CHILD).is_some_and(|name| name == full_test_name) {
        body();
        println!("\n{DONE} {full_test_name}");
        return;
    }
    let directory = tempfile::TempDir::new().expect("private preference directory");
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args(["--exact", full_test_name, "--nocapture", "--test-threads=1"])
        .env("RUNE_PREFS_DIR", directory.path())
        .env(CHILD, full_test_name)
        .output()
        .expect("the private preference child runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{full_test_name} failed with private preferences:\n{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout
            .lines()
            .any(|line| line == format!("{DONE} {full_test_name}")),
        "the child did not complete {full_test_name}:\n{stdout}"
    );
}

#[test]
#[should_panic(expected = "the child did not complete")]
fn isolated_preferences_rejects_a_missing_test() {
    isolated_preferences("test_support::no_such_preference_test", || {
        panic!("a missing test must never execute this body");
    });
}

/// A window with the System theme picked, so a test never paints the
/// host's Omarchy theme (a never-chosen theme follows Omarchy's).
pub(crate) fn window() -> Desk {
    let mut prefs = rune::prefs::Prefs::memory();
    prefs
        .set("theme", &String::new())
        .expect("memory prefs take a theme");
    Desk::with_preferences(&Resolved::offline("test window"), None, prefs)
}

pub(crate) fn settings_window() -> Desk {
    let mut desk = window();
    desk.settings_open = true;
    desk
}

/// An empty, unlocked tab `i`, named after it.
pub(crate) fn tab(i: u8, active: bool) -> crate::desk::Tab {
    crate::desk::Tab {
        stacked: Vec::new(),
        locked: false,
        id: [i; 16],
        name: format!("tab {i}"),
        resources: Vec::new(),
        active,
    }
}

pub(crate) fn input_fixture() -> (Arc<Client>, Runtime<Desk>) {
    input_fixture_showing("")
}

pub(crate) fn input_fixture_showing(output: &str) -> (Arc<Client>, Runtime<Desk>) {
    let mut replica = terminal::Replica::new(120, 40, 1);
    if !output.is_empty() {
        replica.feed(output);
    }
    let mut desk = window();
    replica.show(&mut desk);
    let mut rt = crate::test_support::app(desk, SIZE, SCALE);
    rt.on_key = Some(Desk::key);
    (replica.client, rt)
}

/// The text of the notice `desk` shows; panics when it shows none.
pub(crate) fn notice(desk: &Desk) -> &str {
    &desk.notice.as_ref().expect("a notice is showing").text
}

/// Nothing the window's client queued types into a terminal; drains the queue.
pub(crate) fn no_terminal_input(desk: &Desk) {
    let client = desk.connection.client.as_ref().expect("a client");
    for frame in sent(client) {
        assert!(
            !matches!(
                frame,
                FrameKind::InputKey { .. } | FrameKind::InputPaste { .. }
            ),
            "terminal input leaked: {frame:?}"
        );
    }
}

/// Assert `client` sent nothing that types, points, focuses, writes
/// metadata or decides: a gesture that only looks or navigates.
pub(crate) fn assert_no_input(client: &Client) {
    for frame in sent(client) {
        assert!(!is_input(&frame), "unintended input: {frame:?}");
    }
}

/// [`assert_no_input`], letting the panes report focus and leaving view,
/// as they do while a sheet covers them and after it closes.
pub(crate) fn assert_no_typing(client: &Client) {
    let _ = sent_without_typing(client);
}

/// Retain the checked frames so a simulated server can answer them.
pub(crate) fn sent_without_typing(client: &Client) -> Vec<FrameKind> {
    let frames = sent(client);
    for frame in &frames {
        let pane = match frame {
            FrameKind::SetMetadata { key, .. } => {
                key == phux_protocol::wire::frame::RESOURCE_IN_VIEW_KEY
            }
            FrameKind::InputFocus { .. } => true,
            _ => false,
        };
        assert!(pane || !is_input(frame), "unintended input: {frame:?}");
    }
    frames
}

pub(crate) fn sent(client: &Client) -> Vec<FrameKind> {
    (client.take_outbound().iter())
        .map(|bytes| FrameKind::decode(bytes).expect("an outbound frame").0)
        .collect()
}

fn is_input(frame: &FrameKind) -> bool {
    matches!(
        frame,
        FrameKind::InputKey { .. }
            | FrameKind::InputPaste { .. }
            | FrameKind::InputMouse { .. }
            | FrameKind::InputFocus { .. }
            | FrameKind::SetMetadata { .. }
            | FrameKind::Command {
                command: phux_protocol::wire::frame::Command::ApplyInput { .. }
                    | phux_protocol::wire::frame::Command::NativeAgent { .. },
                ..
            }
    )
}
