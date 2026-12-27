//! The phux app: the desktop app and its phone form.
//!
//! Windows over the shared client runtime, each a sidebar of every session
//! and terminal the server lists, the selected terminal, and a status line.

mod activity;
mod addressable;
mod alerts;
mod askpass;
mod connect;
mod conversation;
mod creature;
mod desk;
mod diag;
mod dock;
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
mod pair;
mod palette;
mod paths;
mod perf;
mod playground;
mod prefs_value;
#[cfg(feature = "native-qualification")]
mod qualification;
mod quick_look;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod scheme;
mod screenshot;
mod session_color;
mod ssh_config;
mod standing;
mod system_settings;
#[allow(clippy::disallowed_methods)] // owner path: theme adapters and catalog
mod theme;
#[cfg(feature = "line2")]
mod two;
mod ui;
mod updates;
#[cfg(test)]
mod wire_fixture;

#[cfg(test)]
mod motion_gate;
#[cfg(test)]
mod test_support;

use desk::Desk;
use phux_config_core::rune::NewWindowScreen;
use rune::{AppSpec, Chrome};

/// The desktop entry's name, and what `phux omarchy setup` tags as a terminal.
const APP_ID: &str = "sh.phux.rune";
const TRAFFIC_LIGHT_TOP: f32 = 14.0;
/// A desktop window's size when nothing says otherwise, and its smallest,
/// in points: narrow enough that the sidebar folds away first
/// (`Desk::sidebar_narrow`).
const DESKTOP_SIZE: (f32, f32) = desk::window_frame::DEFAULT_SIZE;
const DESKTOP_MIN_SIZE: (f32, f32) = (520.0, 360.0);
const DESKTOP_CHROME: Chrome = Chrome {
    full_size_content: true,
    traffic_lights: Some((14.0, TRAFFIC_LIGHT_TOP)),
    drag_regions: true,
};

/// Which running process a later launch hands its links to (Linux; macOS
/// keeps one process per bundle itself). A development build has its own,
/// so `cargo run` never hands its arguments to the installed app.
const INSTANCE_ID: &str = if cfg!(debug_assertions) {
    "sh.phux.rune.dev"
} else {
    APP_ID
};

#[expect(
    clippy::print_stderr,
    clippy::print_stdout,
    reason = "command-line output before any window exists"
)]
pub fn run_desktop() {
    // Every launch mark counts from here (`perf::launch`).
    perf::launch::start();
    // Before any write: the log's first line can already be past the limit.
    file_size::fail_writes_past_the_limit();
    // ssh runs this executable to ask for a password or 2FA code.
    if let Some(code) = askpass::answer() {
        std::process::exit(code);
    }
    // The updater asks a new binary this before trusting it can run here.
    if rune::extra_args().iter().any(|arg| arg == "--version") {
        println!("phux-rune {}", updates::VERSION);
        return;
    }
    diag::install();
    // Desk's destructor closes popup commands and releases server view leases;
    // the performance recorder also flushes on drop. Rune now exits without
    // destructors by default, so retain the window's orderly teardown.
    rune::orderly_exit();
    // The window's Wayland app_id and X11 class: what matches the .desktop
    // entry, the icon, and a compositor's rules (Omarchy's terminal tag).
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
    let phone = options.phone;
    if !accept_launch(&options, &resolved) {
        return;
    }
    // Rune hands `on_open_url` the links among a Linux or Windows launch's
    // arguments; macOS sends its links as Apple events, so a link on a
    // bare binary's command line is handed over here.
    let argv_links = if cfg!(target_os = "macos") {
        options.links.iter().map(|link| link.0.clone()).collect()
    } else {
        Vec::new()
    };
    // Only macOS scripts itself; elsewhere `launch` refuses the flag.
    #[cfg(target_os = "macos")]
    let check_applescript = options.check_applescript.clone();
    let (size, min_size) = if phone {
        ((393.0, 852.0), (320.0, 568.0))
    } else {
        (DESKTOP_SIZE, DESKTOP_MIN_SIZE)
    };
    // The desktop window reopens at the size it closed at, and where it was
    // unless `new-window-screen` names a display.
    let frame = (!phone).then(desk::window_frame::saved).flatten();
    let size = frame.map_or(size, |f| {
        (f.size.0.max(min_size.0), f.size.1.max(min_size.1))
    });
    let file = phux_config_core::loader::load_client().map_or_default(|config| config.rune);
    let screen = file.new_window_screen.unwrap_or_default();
    // Display P3 is the window's colour space, fixed as it opens.
    let p3 = desk::display_p3_at_launch(Some(&file));
    grid::read_as_p3(p3);
    // Where it was, as it was: full screen or zoomed comes back so too.
    let restored = frame.filter(|_| screen == NewWindowScreen::Current);
    let position = restored.map(|f| f.position);
    let spec = app_spec(size, min_size);
    perf::report_to_file();
    let keys = keys::Keymap::new(&file.keys, file.key_defaults != Some(false));
    let mut app = desk::with_menus(rune::App::new(spec).wide_color(p3), &keys)
        .full_screen(restored.is_some_and(|f| f.full_screen))
        .maximized(restored.is_some_and(|f| f.maximized));
    let window = prepare_window(&mut app, &resolved, phone);
    let app = app.init(move || {
        let mut desk = Desk::new(&resolved).with_phone(phone);
        // Use the requested geometry before the root reports its first
        // layout, so the sidebar doesn't resize under the launch message.
        let zoom = desk.ui_zoom();
        desk.window_laid_out([size.0 / zoom, size.1 / zoom]);
        // Hidden until it has more than its ground to show (`Stage::hidden`).
        desk.link.stage.hidden = !phone;
        desk.machines.window = Some(window.clone());
        desk.onboarding.dock.window = Some(window);
        desk.machines.pending = argv_links;
        #[cfg(target_os = "macos")]
        if let Some(report) = check_applescript {
            desk.check_applescript(report);
        }
        desk
    });
    let app = ordinary(app, position, !phone)
        // With the quick terminal's chord set or the menu bar icon up,
        // closing the window keeps the app for them; the Dock (or the icon's
        // Show phux) brings the window back. While another window is open,
        // closing this one only hides it.
        .keep_running()
        // What the system opens with the app reaches this, the first window,
        // and goes on to the window in front.
        .on_open_url(|desk: &mut Desk, url, tx| {
            let url = url.to_owned();
            desk.for_front(tx, move |desk, tx| desk.open_from_system(&url, tx));
        })
        // Finder's Open With, a drop on the Dock icon, `open -a`: a tab at
        // each folder (`CFBundleDocumentTypes` in the bundle's Info.plist).
        .on_open_files(|desk: &mut Desk, paths, tx| {
            let paths = paths.to_vec();
            desk.for_front(tx, move |desk, _| desk.open_files(&paths));
        });
    run_app(app, &options, screen);
}

/// Tab reaches every control, Settings' switches and menus too, with macOS
/// Keyboard navigation (Full Keyboard Access) off, as it does on Linux.
pub(crate) const TAB_VISITS_CONTROLS: bool = true;

/// What every ordinary window has, the main one and each New Window opens:
/// its frame and chrome, and its focus, close and quit hooks. A `hidden`
/// one opens off screen; its `Desk` shows it.
fn ordinary(app: rune::App<Desk>, position: Option<(i32, i32)>, hidden: bool) -> rune::App<Desk> {
    // Linux: the titlebar is the app's own. Where the compositor draws no
    // frame (GNOME), Rune takes its bar away and adds the caption buttons;
    // KDE, Hyprland and X11 keep theirs.
    #[cfg(target_os = "linux")]
    let app = app.titlebar(rune::Titlebar::new(phux_design::tokens::SPACE.titlebar_h));
    app.chrome(DESKTOP_CHROME)
        .standard_menus()
        .on_quit(|desk: &mut Desk, _| {
            desk.flush_closed_tabs();
            desk.send_held_answer();
            desk.save_frame();
        })
        .on_close(|desk: &mut Desk, tx| desk.window_closed(tx))
        // Transparent so the glass slider can show Liquid Glass behind the
        // chrome; the root paints it solid until glass is turned up.
        .window_options({
            let options = rune::WindowOptions::default()
                .transparent(cfg!(target_os = "macos"))
                .visible(!hidden);
            match position {
                Some(at) => options.position(at),
                None => options,
            }
        })
        // Rune's native host drops on_modifiers; keep logical events.
        .modifier_keys()
        .tab_visits_controls(TAB_VISITS_CONTROLS)
        .on_ime(|desk: &mut Desk, event, tx| desk.runtime_ime(event, tx))
        .on_focus(|desk: &mut Desk, focused, _| desk.window_focus(focused))
        .on_placement(|desk: &mut Desk, placement, _| desk.window_placed(placement))
        .on_frame_drawn(|rt: &rune::Runtime<Desk>| rt.state.drawn())
        .on_rest(|desk: &mut Desk, _| crate::features::on_rest(desk))
}

/// A window New Window opens, at `size` points and `position` pixels, its
/// menu bar showing `keys`, whose `Desk` `init` makes from the window's own
/// handle as it starts. Closing it ends it, unlike the main window.
pub(crate) fn extra_window(
    size: (f32, f32),
    position: Option<(i32, i32)>,
    keys: &keys::Keymap,
    init: impl FnOnce(rune::AppHandle<Desk>) -> Desk + 'static,
) -> rune::App<Desk> {
    let app = desk::with_menus(rune::App::new(app_spec(size, DESKTOP_MIN_SIZE)), keys);
    let me = app.handle();
    ordinary(app.init(move || init(me)), position, false)
}

/// Register the ordinary main window's features and optional quick-terminal panel.
fn prepare_window(
    app: &mut rune::App<Desk>,
    resolved: &launch::Resolved,
    phone: bool,
) -> rune::AppHandle<Desk> {
    // Its chord is registered only after the windows have started.
    let panel = (!phone).then(|| desk::quick::add(app, resolved.clone()));
    let window = app.handle();
    desk::windows::register(desk::windows::MAIN, window.clone());
    features::launch(&window);
    if let Some(panel) = panel {
        window.update(move |desk, _| desk.arm_quick(panel.0, panel.1));
    }
    window
}

/// Preserve desktop callbacks and performance recording for both ordinary and qualified runs.
fn run_app(app: rune::App<Desk>, options: &launch::Options, screen: NewWindowScreen) {
    let phone = options.phone;
    let opened = move |window: &rune::WindowHandle| {
        perf::launch::mark(perf::launch::Mark::WindowShown);
        if !phone {
            desk::window_frame::opened(window);
            desk::window_frame::place(window, screen);
        }
    };
    let mut perf_hook = perf::frame_hook();
    let app = app.on_frame_encoded(move |frame| {
        if let Some(hz) = frame.refresh_hz() {
            crate::features::set_display_hz(hz);
        }
        if let Some(record) = &mut perf_hook {
            record(frame);
        }
    });
    #[cfg(feature = "native-qualification")]
    qualification::run(app, options, opened);
    #[cfg(not(feature = "native-qualification"))]
    {
        let _ = options;
        app.on_window(opened).run();
    }
}

/// Keep an aimed run separate; hand a plain launch to the running window.
fn accept_launch(options: &launch::Options, resolved: &launch::Resolved) -> bool {
    // One window takes pairing links. A run aimed at a server or a session,
    // the phone form and headless tooling stand alone.
    let plain =
        !resolved.aimed && options.session.is_none() && !options.phone && !rune::is_headless();
    if plain && !rune::single_instance(INSTANCE_ID) {
        return false;
    }
    // An older installed entry gains the link handler; development builds
    // leave the installed app's entry alone.
    #[cfg(target_os = "linux")]
    if plain && !cfg!(debug_assertions) {
        std::thread::spawn(scheme::repair);
    }
    true
}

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
