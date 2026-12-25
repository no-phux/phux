//! Terminal restoration, input mode, handoff, and panic guard tests.
use super::*;

static TERMINAL_RESET_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Serialize the tests that drive the process-global terminal mode flags.
fn reset_lock() -> std::sync::MutexGuard<'static, ()> {
    TERMINAL_RESET_TEST_LOCK
        .lock()
        .expect("terminal reset test lock")
}

/// Entry enables bracketed paste, focus reports, and (when configured)
/// mouse capture; the reset undoes them before leaving the alt screen.
#[test]
fn outer_terminal_modes_enable_and_disable_bytes() {
    let _guard = reset_lock();
    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
    ALT_SCREEN_ACTIVE.store(false, Ordering::SeqCst);

    let mut entry = Vec::new();
    write_enter_alt_screen(&mut entry, true).unwrap();
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?2004h"),
        "entry must enable bracketed paste framing: {entry:?}"
    );
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?1004h"),
        "entry must enable focus reports: {entry:?}"
    );
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?1002h"),
        "entry must enable button-motion tracking: {entry:?}"
    );
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?1006h"),
        "entry must enable SGR coordinates: {entry:?}"
    );
    // Set by install on a real attach; needed for the full leave path.
    ALT_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
    // Reset emits the leave pair before the ?1049l alt-screen leave.
    let mut reset = Vec::new();
    write_terminal_reset(&mut reset).unwrap();
    let pos_2004l = reset
        .windows(8)
        .position(|w| w == b"\x1b[?2004l")
        .expect("reset must disable bracketed paste framing");
    assert!(
        reset.windows(8).any(|w| w == b"\x1b[?1004l"),
        "reset must disable focus reports: {reset:?}"
    );
    let pos_1006l = reset
        .windows(8)
        .position(|w| w == b"\x1b[?1006l")
        .expect("reset must disable SGR coordinates");
    let pos_1002l = reset
        .windows(8)
        .position(|w| w == b"\x1b[?1002l")
        .expect("reset must disable button-motion");
    let pos_1049l = reset
        .windows(8)
        .position(|w| w == b"\x1b[?1049l")
        .expect("reset must leave the alt screen");
    assert!(
        pos_2004l < pos_1049l && pos_1006l < pos_1049l && pos_1002l < pos_1049l,
        "outer-terminal mode resets must precede the alt-screen leave: {reset:?}"
    );
}

/// The cursor's shape is asked for on entry, and what the terminal answered
/// is what every reset gives back.
#[test]
fn the_cursor_gets_back_the_shape_it_had() {
    let _guard = reset_lock();
    let pos = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let mut entry = Vec::new();
    assert!(write_enter_alt_screen(&mut entry, false).is_ok());
    assert!(pos(&entry, b"\x1bP$q q\x1b\\").is_some(), "{entry:?}");

    let mut parser = phux_client::attach::input::StdinParser::new();
    parser.feed(b"\x1bP1$r2 q\x1b\\");
    crate::attach::cursor_shape::hear_cursor_shape(&mut parser);
    ALT_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
    let mut reset = Vec::new();
    assert!(write_terminal_reset(&mut reset).is_ok());
    phux_crash::terminal::set_cursor_shape(0);
    let (shape, leave) = (pos(&reset, b"\x1b[2 q"), pos(&reset, b"\x1b[?1049l"));
    assert!(shape.is_some() && shape < leave, "{reset:?}");
}

/// The kitty keyboard push lands on the alt screen (after `?1049h`) and
/// the shared reset pops it before `?1049l`; a reset with no alt screen
/// active pops nothing, so it never eats a stack entry phux did not push.
#[test]
fn host_kitty_keyboard_is_pushed_on_entry_and_popped_on_reset() {
    let _guard = reset_lock();
    let pos = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);

    let mut entry = Vec::new();
    write_enter_alt_screen(&mut entry, false).unwrap();
    let push = pos(&entry, b"\x1b[>5u").expect("entry pushes kitty flags");
    assert!(pos(&entry, b"\x1b[?1049h").expect("alt screen") < push);

    ALT_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
    let mut reset = Vec::new();
    write_terminal_reset(&mut reset).unwrap();
    assert!(
        pos(&reset, b"\x1b[0 q").is_some(),
        "the cursor's shape is the host's again: {reset:?}"
    );
    let pop = pos(&reset, b"\x1b[<u").expect("reset pops kitty flags");
    assert!(pop < pos(&reset, b"\x1b[?1049l").expect("alt screen leave"));

    let mut again = Vec::new();
    write_terminal_reset(&mut again).unwrap();
    assert_eq!(pos(&again, b"\x1b[<u"), None, "idempotent reset: {again:?}");
}

#[test]
fn clean_detach_records_the_complete_reset_before_finalizing() {
    let _guard = reset_lock();
    HOVER_TRACKING_ACTIVE.store(true, Ordering::SeqCst);
    MOUSE_CAPTURE_ACTIVE.store(true, Ordering::SeqCst);
    ALT_SCREEN_ACTIVE.store(true, Ordering::SeqCst);

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("detach.cast");
    let recorder = Rc::new(RefCell::new(
        SessionRecorder::create(&path, None, phux_record::cast::CastVersion::V2).expect("recorder"),
    ));
    let mut reset = Vec::new();
    write_terminal_reset_and_finalize(&mut reset, Some(&recorder));

    let cast = std::fs::read(&path).expect("read cast");
    let text = String::from_utf8(cast.clone()).expect("cast utf-8");
    assert!(
        text.lines()
            .next()
            .is_some_and(|line| line.contains("\"duration\":")),
        "clean detach must backfill duration"
    );
    let (_, events) = phux_record::cast::read_cast(cast.as_slice()).expect("parse cast");
    let recorded_reset: String = events
        .iter()
        .filter(|event| event.code == phux_record::cast::EventCode::Output)
        .map(|event| event.data.as_str())
        .collect();
    assert_eq!(
        recorded_reset.as_bytes(),
        reset,
        "the recorder must capture every reset byte before it is finalized"
    );
}

/// `mouse = false` skips mouse DECSET but keeps bracketed paste.
#[test]
fn mouse_capture_disabled_emits_no_decset() {
    let _guard = reset_lock();
    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
    ALT_SCREEN_ACTIVE.store(false, Ordering::SeqCst);

    let mut entry = Vec::new();
    write_enter_alt_screen(&mut entry, false).unwrap();
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?2004h"),
        "mouse=false must still enable bracketed paste: {entry:?}"
    );
    assert!(
        !entry.windows(8).any(|w| w == b"\x1b[?1002h"),
        "mouse=false must not enable tracking: {entry:?}"
    );
    assert!(
        entry.windows(8).any(|w| w == b"\x1b[?1049h"),
        "alt-screen enter still emitted: {entry:?}"
    );
    // With capture never set, reset emits no mouse-disable bytes.
    let mut reset = Vec::new();
    write_terminal_reset(&mut reset).unwrap();
    assert!(
        reset.windows(8).any(|w| w == b"\x1b[?2004l"),
        "reset must always disable bracketed paste: {reset:?}"
    );
    assert!(
        !reset.windows(8).any(|w| w == b"\x1b[?1002l"),
        "no capture ⇒ no mouse-disable on reset: {reset:?}"
    );
    assert!(
        !reset.windows(8).any(|w| w == b"\x1b[?1006l"),
        "no capture ⇒ no SGR mouse-disable on reset: {reset:?}"
    );
}

/// Leave pair when dropping, enter pair when restoring, nothing when
/// unchanged.
#[test]
fn sync_mouse_capture_emits_transitions_only() {
    let _guard = reset_lock();
    MOUSE_CAPTURE_ACTIVE.store(true, Ordering::SeqCst);

    // Already on ⇒ no bytes.
    let mut out = Vec::new();
    sync_mouse_capture(&mut out, true).unwrap();
    assert!(out.is_empty(), "no transition ⇒ no bytes: {out:?}");

    // On → off emits the reverse-order leave pair.
    sync_mouse_capture(&mut out, false).unwrap();
    assert_eq!(out, b"\x1b[?1006l\x1b[?1002l");

    // Off is now recorded ⇒ a second off is a no-op.
    out.clear();
    sync_mouse_capture(&mut out, false).unwrap();
    assert!(out.is_empty(), "idempotent off ⇒ no bytes: {out:?}");

    // Off → on emits the entry pair, and the reset path sees capture as
    // active again (the shared MOUSE_CAPTURE_ACTIVE flag).
    sync_mouse_capture(&mut out, true).unwrap();
    assert_eq!(out, b"\x1b[?1002h\x1b[?1006h");
    assert!(MOUSE_CAPTURE_ACTIVE.load(Ordering::SeqCst));

    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
}

/// Hover is raised only on top of live capture and always unwound.
#[test]
fn sync_hover_tracking_rides_on_top_of_capture() {
    let _guard = reset_lock();
    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
    HOVER_TRACKING_ACTIVE.store(false, Ordering::SeqCst);

    // No capture ⇒ the client has no business reporting motion.
    let mut out = Vec::new();
    sync_hover_tracking(&mut out, true).unwrap();
    assert!(out.is_empty(), "capture off ⇒ no hover bytes: {out:?}");
    assert!(!HOVER_TRACKING_ACTIVE.load(Ordering::SeqCst));

    // With capture live, opening a menu raises any-motion once.
    MOUSE_CAPTURE_ACTIVE.store(true, Ordering::SeqCst);
    sync_hover_tracking(&mut out, true).unwrap();
    assert_eq!(out, b"\x1b[?1003h");
    out.clear();
    sync_hover_tracking(&mut out, true).unwrap();
    assert!(out.is_empty(), "no transition ⇒ no bytes: {out:?}");

    // Closing it drops any-motion and re-asserts button-event tracking,
    // so divider drags survive the round trip.
    sync_hover_tracking(&mut out, false).unwrap();
    assert_eq!(out, b"\x1b[?1003l\x1b[?1002h");

    // Capture dropping (focus moved to an opted-out pane) while a menu
    // is open must not strand `?1003h` on the host terminal.
    out.clear();
    sync_hover_tracking(&mut out, true).unwrap();
    assert_eq!(out, b"\x1b[?1003h");
    out.clear();
    sync_mouse_capture(&mut out, false).unwrap();
    assert_eq!(out, b"\x1b[?1003l\x1b[?1006l\x1b[?1002l");
    assert!(!HOVER_TRACKING_ACTIVE.load(Ordering::SeqCst));

    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
}

/// Capture follows focus — wanted iff the global gate is on
/// AND the focused pane has not opted out.
#[test]
fn desired_mouse_capture_follows_focused_pane_optout() {
    let t1 = ResourceId::local(1);
    let t2 = ResourceId::local(2);
    let mut optout = std::collections::HashSet::new();
    optout.insert(t2.clone());

    // Global gate off wins unconditionally.
    assert!(!desired_mouse_capture(false, Some(&t1), &optout));
    assert!(!desired_mouse_capture(false, None, &optout));
    // Gate on: an opted-in focused pane (or none yet) keeps capture.
    assert!(desired_mouse_capture(true, Some(&t1), &optout));
    assert!(desired_mouse_capture(true, None, &optout));
    // Gate on but the focused pane opted out ⇒ capture drops.
    assert!(!desired_mouse_capture(true, Some(&t2), &optout));
}

/// `[chrome] title` fills each placeholder once and drops control bytes, so
/// a pane title cannot end the OSC early.
#[test]
fn outer_title_fills_placeholders_and_drops_controls() {
    assert_eq!(
        outer_title("{session}: {window}", "work", "vim"),
        "work: vim"
    );
    assert_eq!(outer_title("{session}", "{window}", "vim"), "{window}");
    assert_eq!(outer_title("{x} {window", "s", "w"), "{x} {window");
    assert_eq!(outer_title("{window}", "s", "a\x07\x1b]2;b"), "a]2;b");
    assert_eq!(outer_title("", "s", "w"), "");
}

/// The first title saves the host's, a change rewrites only the title, an
/// empty format hands the old one back, and so does the reset.
#[test]
fn outer_title_pushes_once_and_pops_on_reset() {
    let _guard = reset_lock();
    *OUTER_TITLE.lock().expect("title") = None;
    let mut out = Vec::new();
    sync_outer_title(&mut out, "s: a").expect("write");
    sync_outer_title(&mut out, "s: a").expect("write");
    sync_outer_title(&mut out, "s: b").expect("write");
    assert_eq!(out, b"\x1b[22;2t\x1b]2;s: a\x07\x1b]2;s: b\x07");
    out.clear();
    sync_outer_title(&mut out, "").expect("write");
    sync_outer_title(&mut out, "").expect("write");
    assert_eq!(out, b"\x1b[23;2t");
    out.clear();
    sync_outer_title(&mut out, "s: c").expect("write");
    write_terminal_reset(&mut out).expect("reset");
    assert!(out.starts_with(b"\x1b[22;2t\x1b]2;s: c\x07"), "{out:?}");
    assert!(out.ends_with(b"\x1b[23;2t"), "{out:?}");
}

/// A program-set cursor colour reaches the host once, a change rewrites it,
/// losing it resets the host's, and the teardown resets it too. A client
/// that never saw one writes nothing, even on teardown.
#[test]
fn outer_cursor_color_writes_on_change_and_resets_on_teardown() {
    use libghostty_vt::color::Rgb;
    let _guard = reset_lock();
    *OUTER_CURSOR_COLOR.lock().expect("color") = None;
    let mut out = Vec::new();
    sync_outer_cursor_color(&mut out, None).expect("write");
    write_terminal_reset(&mut out).expect("reset");
    assert!(!out.windows(4).any(|w| w == b"\x1b]11"), "{out:?}");
    out.clear();

    let red = Some(Rgb {
        r: 0xff,
        g: 0,
        b: 0,
    });
    let teal = Some(Rgb {
        r: 0,
        g: 0x80,
        b: 0x80,
    });
    sync_outer_cursor_color(&mut out, red).expect("write");
    sync_outer_cursor_color(&mut out, red).expect("write");
    sync_outer_cursor_color(&mut out, teal).expect("write");
    sync_outer_cursor_color(&mut out, None).expect("write");
    sync_outer_cursor_color(&mut out, None).expect("write");
    assert_eq!(
        out,
        b"\x1b]12;#ff0000\x07\x1b]12;#008080\x07\x1b]112\x07".as_slice()
    );
    out.clear();

    sync_outer_cursor_color(&mut out, red).expect("write");
    write_terminal_reset(&mut out).expect("reset");
    assert!(out.starts_with(b"\x1b]12;#ff0000\x07"), "{out:?}");
    assert_eq!(
        out.windows(6).filter(|w| *w == b"\x1b]112\x07").count(),
        1,
        "{out:?}"
    );
    out.clear();
    write_terminal_reset(&mut out).expect("reset again");
    assert!(!out.windows(6).any(|w| w == b"\x1b]112\x07"), "{out:?}");
}

/// Only a colour the program set counts: not the theme's default, and not
/// after the program resets it.
#[test]
fn program_cursor_color_ignores_the_theme_default() {
    use libghostty_vt::color::Rgb;
    let mut terminal = libghostty_vt::Terminal::new(10, 2).expect("terminal");
    assert_eq!(program_cursor_color(&terminal), None);
    terminal
        .set_default_cursor_color(Some(Rgb { r: 1, g: 2, b: 3 }))
        .expect("theme cursor");
    assert_eq!(program_cursor_color(&terminal), None);
    terminal.vt_write(b"\x1b]12;#ff0000\x07");
    assert_eq!(
        program_cursor_color(&terminal),
        Some(Rgb {
            r: 0xff,
            g: 0,
            b: 0
        })
    );
    terminal.vt_write(b"\x1b]112\x07");
    assert_eq!(program_cursor_color(&terminal), None);
}

/// Nobody has set `RUST_BACKTRACE` when it happens.
#[test]
fn a_panic_logs_the_names_of_functions() {
    use tracing_subscriber::layer::SubscriberExt as _;

    #[inline(never)]
    fn breaks_here() {
        panic!("forced");
    }

    let buf = crate::test_util::LogBuf::default();
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(buf.clone());
    let subscriber = tracing_subscriber::registry().with(layer);
    tracing::subscriber::with_default(subscriber, || {
        tracing_core::callsite::rebuild_interest_cache();
        super::install_panic_hook_once();
        assert!(std::panic::catch_unwind(breaks_here).is_err());
    });
    let log = buf.text();
    assert!(
        log.contains("client panic") && log.contains(" 0: "),
        "{log}"
    );
    // CI takes the names out of its test binaries.
    let here = std::backtrace::Backtrace::force_capture().to_string();
    if here.contains("a_panic_logs") {
        assert!(log.contains("breaks_here"), "{log}");
    }
}
