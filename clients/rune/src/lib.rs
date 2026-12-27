//! The phux phone app, and a window that shows it on a computer.
//!
//! The iPhone app reaches it through `mobile` (ios/bridge), Android through
//! `handset`, and `phux-rune --phone` through [`run_window`].

mod activity;
mod addressable;
mod alerts;
mod connect;
mod creature;
mod desk;
mod diag;
mod document_viewer;
mod features;
mod file_size;
mod galaxy;
#[allow(clippy::disallowed_methods)]
// terminal content: SGR faint and underlines are the VT's, not chrome
mod grid;
mod handoff;
pub mod handset;
mod host_color;
mod inbox;
mod keys;
mod launch;
mod links;
mod machines;
pub mod mobile;
mod num;
mod onboarding;
mod palette;
mod paths;
mod perf;
mod playground;
mod prefs_value;
mod quick_look;
mod session_color;
mod ssh_config;
#[allow(clippy::disallowed_methods)] // owner path: theme adapters and catalog
mod theme;
#[cfg(feature = "line2")]
mod two;
mod ui;
#[cfg(test)]
mod wire_fixture;

#[cfg(test)]
mod motion_gate;
#[cfg(test)]
mod test_support;

use desk::Desk;
use rune::AppSpec;

/// This build's version.
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The window's Wayland `app_id` and X11 class.
const APP_ID: &str = "sh.phux.rune";
/// An iPhone's screen in points, and the smallest one the app draws for.
const SIZE: (f32, f32) = (393.0, 852.0);
const MIN_SIZE: (f32, f32) = (320.0, 568.0);

/// The phone app in a window (`phux-rune --phone`), to try and test it with.
#[expect(
    clippy::print_stderr,
    reason = "command-line output before any window exists"
)]
pub fn run_window() {
    // Before any write: the log's first line can already be past the limit.
    file_size::fail_writes_past_the_limit();
    diag::install();
    // Desk's destructor releases server view leases; the performance recorder
    // also flushes on drop. Rune exits without destructors by default.
    rune::orderly_exit();
    rune::set_app_id(APP_ID);
    rune::prewarm_gpu();
    // Rune keeps its own flags (`--snap`, `--script`, ...); the rest are ours.
    let options = match launch::Options::parse(rune::extra_args().iter().cloned()) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    // The window opens first; `Desk::listen` finds the server on a worker.
    let resolved = launch::resolve(&options);
    grid::read_as_p3(false);
    perf::report_to_file();
    let app = rune::App::new(app_spec(SIZE, MIN_SIZE)).wide_color(false);
    let window = app.handle();
    let mut perf_hook = perf::frame_hook();
    app.init(move || {
        let mut desk = Desk::new(&resolved).with_phone(true);
        desk.window_laid_out(SIZE.into());
        desk.machines.window = Some(window);
        desk.machines.pending = options.links.iter().map(|link| link.0.clone()).collect();
        desk
    })
    .on_open_url(|desk: &mut Desk, url, _| desk.open_system_link(url))
    // Rune's native host drops on_modifiers; keep logical events.
    .modifier_keys()
    .tab_visits_controls(TAB_VISITS_CONTROLS)
    .on_ime(|desk: &mut Desk, event, tx| desk.runtime_ime(event, tx))
    .on_focus(|desk: &mut Desk, focused, _| desk.focus_changed(focused))
    .on_frame_drawn(|rt: &rune::Runtime<Desk>| rt.state.drawn())
    .on_rest(|desk: &mut Desk, _| features::on_rest(desk))
    .on_frame_encoded(move |frame| {
        if let Some(hz) = frame.refresh_hz() {
            features::set_display_hz(hz);
        }
        if let Some(record) = &mut perf_hook {
            record(frame);
        }
    })
    .run();
}

/// Tab reaches every control, Settings' switches and menus too, with macOS
/// Keyboard navigation (Full Keyboard Access) off, as it does on Linux.
pub(crate) const TAB_VISITS_CONTROLS: bool = true;

pub(crate) fn app_spec(size: (f32, f32), min_size: (f32, f32)) -> AppSpec<Desk> {
    AppSpec {
        min_size: Some(min_size),
        fonts: grid::FONTS,
        families: grid::FAMILIES,
        setup: Some(|desk: &mut Desk, waker| desk.listen(waker)),
        poll: Some(|desk: &mut Desk, clock, tx| desk.poll(clock, tx)),
        on_key: Some(|desk: &mut Desk, event, tx| desk.key(event, tx)),
        ..AppSpec::new("phux", size, placeholder_init, ui::view)
    }
}

/// `AppSpec` needs a plain `fn`; `App::init` supplies the real state.
fn placeholder_init() -> Desk {
    Desk::new(&launch::resolve(&launch::Options::default()))
}
