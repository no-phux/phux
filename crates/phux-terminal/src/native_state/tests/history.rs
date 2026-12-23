use libghostty_vt::{
    fmt::{Format, Formatter},
    snapshot::{FeedDecoder, FeedIncrementalDecoder},
};

use super::*;

/// A decoder that has read `capture` up to READY.
fn read_ready(
    capture: &mut NativeManagedCapture,
) -> Result<FeedIncrementalDecoder<'static>, Box<dyn std::error::Error>> {
    let mut feed = FeedDecoder::new(MAX_NATIVE_PREFIX_BYTES)?;
    feed.set_max_continuation_bytes(CONTINUATION_LIMIT)?;
    let mut record = vec![0; capture.max_record_bytes()];
    loop {
        let chunk = capture.step(&mut record)?;
        feed.feed(chunk.bytes)?;
        if matches!(chunk.kind, NativeCheckpointChunkKind::Ready) {
            return Ok(feed.ready()?);
        }
    }
}

/// Every line `terminal` holds, the oldest first.
fn lines(terminal: &GhosttyTerminal<'static>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut formatter = Formatter::new(terminal)?;
    formatter.set_format(Format::Plain)?;
    let text = String::from_utf8(formatter.format_alloc(None)?.to_vec())?;
    Ok(text
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect())
}

/// Every line a client has once it read all history, `max_rows` rows to a page at most.
fn read_whole(
    manager: &mut NativeTerminalManager,
    max_rows: u32,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let limits = BootstrapLimits::default();
    let mut capture = manager.capture(limits)?;
    let mut ready = read_ready(&mut capture)?;
    let (cursor, seed) = manager.finish_generation_capture(capture)?;
    install(manager, cursor, seed);
    let mut framing = phux_protocol::snapshot_framing::HistoryFraming::default();
    let mut index = 0;
    loop {
        let bytes = limits.max_history_page_bytes();
        let record = history_at(manager, &cursor, index, bytes, max_rows)?;
        let (_, suffix) = framing.prepare(&record.bytes).ok_or("history framing")?;
        let suffix = suffix.as_ref().map_or(&[][..], |bytes| &bytes[..]);
        ready.feed_parts(&record.bytes, suffix)?;
        ready.next()?;
        if record.finish {
            return lines(ready.terminal_mut());
        }
        index += 1;
    }
}

#[test]
fn image_payload_is_a_zero_row_history_unit_not_finish() {
    let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
    terminal
        .set_continuation_max_bytes(CONTINUATION_LIMIT)
        .unwrap();
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal).unwrap();
    terminal.resize(20, 4, 8, 16).unwrap();
    terminal.vt_write(b"\x1b_Ga=T,f=32,s=1,v=1,i=42,c=2,r=2,C=1;/wAA/w==\x1b\\");
    let mut manager = NativeTerminalManager::new(terminal, 2).unwrap();
    let (cursor, max_bytes, max_rows) =
        install_leased_generation(&mut manager, BootstrapLimits::default());
    let image = history_at(&manager, &cursor, 0, max_bytes, max_rows).unwrap();
    assert_eq!(image.rows, 0);
    assert!(
        !image.finish,
        "zero image rows must not terminate history delivery"
    );
    assert!(!image.bytes.is_empty());
    let finish = history_at(&manager, &cursor, 1, max_bytes, max_rows).unwrap();
    assert!(finish.finish);
    assert_eq!(finish.rows, 0);
}

/// A snapshot over the retained-storage cap cannot hand out a history cursor
/// that finishes, so the pane comes with its screen. The source stays as it was.
#[test]
fn over_cap_image_snapshot_is_captured_as_a_screen_without_harming_the_terminal() {
    let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal).unwrap();
    // Fill almost the entire 64 MiB image budget using 48 KiB records. Their
    // metadata/envelopes make the encoded snapshot larger than 64 MiB even
    // though every individual unit fits the negotiated 1 MiB page limit.
    let pixels = "A".repeat(64 * 1024);
    let count = 64 * 1024 * 1024 / (128 * 128 * 3);
    for id in 1..=count {
        terminal
            .vt_write(format!("\x1b_Ga=T,f=24,s=128,v=128,i={id},q=2;{pixels}\x1b\\").as_bytes());
    }
    let mut manager = NativeTerminalManager::new(terminal, 1).unwrap();
    manager.vt_write(b"\x1b[Hstill here");
    let mut capture = manager
        .capture(BootstrapLimits::default())
        .expect("the screen alone fits");
    assert!(matches!(
        read_ready(&mut capture)
            .and_then(|mut ready| lines(ready.terminal_mut()))
            .map(|lines| lines[0].clone())
            .as_deref(),
        Ok("still here")
    ));
    manager.abort_generation_capture(capture);
    assert!(
        manager
            .try_terminal()
            .unwrap()
            .kitty_graphics()
            .unwrap()
            .image(u32::try_from(count).unwrap())
            .is_some()
    );
    manager.vt_write(b"\x1b_Ga=d,d=A,q=2;\x1b\\still-live");
    let capture = manager
        .capture(BootstrapLimits::default())
        .expect("capture works after removing image data");
    manager.abort_generation_capture(capture);
}

/// An image wider than the negotiated page is left out of the capture, so one
/// picture cannot make its pane, and the session around it, unattachable. A
/// viewer that negotiates wide enough pages still gets it.
#[test]
fn oversized_image_unit_is_left_out_without_losing_the_source() {
    let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal).unwrap();
    let pixels = "A".repeat(4 * 1024 * 1024);
    terminal.vt_write(format!("\x1b_Ga=T,f=24,s=1024,v=1024,i=42,q=2;{pixels}\x1b\\").as_bytes());
    let mut manager = NativeTerminalManager::new(terminal, 1).unwrap();
    assert!(
        manager
            .try_terminal()
            .unwrap()
            .kitty_graphics()
            .unwrap()
            .image(42)
            .is_some()
    );
    let (cursor, max_bytes, max_rows) =
        install_leased_generation(&mut manager, BootstrapLimits::default());
    assert!(
        matches!(history_at(&manager, &cursor, 0, max_bytes, max_rows), Ok(only) if only.finish),
        "the image is the only history unit, and is absent"
    );
    assert!(manager.release_generation(&cursor).is_ok());
    // The source keeps its image: wider pages still deliver it.
    let limits = BootstrapLimits::clamped(
        phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES,
        phux_protocol::MAX_HISTORY_PAGE_BYTES,
    );
    let (cursor, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
    let image = history_at(&manager, &cursor, 0, max_bytes, max_rows).unwrap();
    assert_eq!(image.rows, 0);
    assert!(
        image.bytes.len() > usize::try_from(phux_protocol::DEFAULT_HISTORY_PAGE_BYTES).unwrap()
    );
    assert!(!image.finish);
    assert!(
        history_at(&manager, &cursor, 1, max_bytes, max_rows)
            .unwrap()
            .finish
    );
    drop(image);
    manager.release_generation(&cursor).unwrap();
    manager.vt_write(b"\x1b_Ga=d,d=A,q=2;\x1b\\live-after-capture");
    let capture = manager.capture(BootstrapLimits::default()).unwrap();
    manager.abort_generation_capture(capture);
}

/// Encoded history is immutable, shared, and independent of source pruning.
#[test]
fn immutable_history_survives_source_pruning_for_every_owner() {
    let limits = BootstrapLimits::default();
    let mut manager =
        NativeTerminalManager::new(deep_terminal(2 * 1024 * 1024), 4).expect("native manager");
    let (cursor, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
    manager
        .retain_generation(&cursor)
        .expect("second generation owner");
    let expected =
        history_at(&manager, &cursor, 1, max_bytes, max_rows).expect("encoded second page");
    for row in 0..200_000 {
        manager.vt_write(format!("evicting-{row:06}\r\n").as_bytes());
    }

    let first = history_at(&manager, &cursor, 1, max_bytes, max_rows)
        .expect("source pruning cannot change encoded history");
    let second = history_at(&manager, &cursor, 1, max_bytes, max_rows)
        .expect("the second owner reads the same immutable page");
    assert_eq!(first, expected);
    assert_eq!(second, expected);
    assert_eq!(first.bytes.as_ptr(), second.bytes.as_ptr());
    assert!(drain_generation(&manager, &cursor, 0, max_bytes, max_rows).unwrap() > 0);
}

/// A wide, styled pane still pages under the default 1 MiB page limit.
#[test]
fn a_wide_styled_pane_pages_under_the_default_page_limit() {
    let limits = BootstrapLimits::default();
    let mut manager =
        NativeTerminalManager::new(deep_terminal(2 * 1024 * 1024), 4).expect("native manager");
    let (cursor, _, max_rows) = install_leased_generation(&mut manager, limits);
    let rows = drain_generation(
        &manager,
        &cursor,
        0,
        limits.max_history_page_bytes(),
        max_rows,
    )
    .expect("every slice fits the default page limit");
    assert!(rows > 500, "the pane's history was delivered: {rows} rows");
}

/// Only generation lifecycle changes invalidate encoded history; source
/// clear/reset cannot mutate bytes that have already been captured.
#[test]
fn a_live_lease_survives_invalidation_and_manager_teardown() {
    let limits = BootstrapLimits::default();
    let mut manager =
        NativeTerminalManager::new(paged_history_terminal(), 2).expect("native manager");

    let alternate = lease_through(
        &mut manager,
        limits,
        b"\x1b[?1049halternate screen output\r\n\x1b[?1049l",
    );
    assert!(
        matches!(alternate, Ok(rows) if rows > 0),
        "the primary screen's history is untouched by an alternate-screen \
             visit: {alternate:?}"
    );
    let erased = lease_through(&mut manager, limits, b"\x1b[3J");
    assert!(
        matches!(erased, Ok(rows) if rows > 0),
        "erasing source scrollback preserves encoded history: {erased:?}"
    );
    let reset = lease_through(&mut manager, limits, b"\x1bc");
    assert!(
        matches!(reset, Ok(rows) if rows > 0),
        "a source reset preserves encoded history: {reset:?}"
    );

    let (resized, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
    history_at(&manager, &resized, 0, max_bytes, max_rows)
        .expect("HISTORY_BEGIN from a live lease");
    manager.resize(21, 4, 8, 16).expect("resize live terminal");
    assert!(
        !manager.has_generation(&resized),
        "resize retires every generation; the actor tombstones them as Resize"
    );
    assert_eq!(
        manager.history_record_at(&resized, 1, max_bytes, max_rows),
        Err(NativeStateError::InvalidHandle)
    );

    let (live, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
    history_at(&manager, &live, 0, max_bytes, max_rows).expect("HISTORY_BEGIN from a live lease");
    drop(manager);
}

#[test]
fn pixel_only_resize_preserves_a_live_history_cursor() {
    let limits = BootstrapLimits::default();
    let terminal = paged_history_terminal();
    let (cols, rows) = (terminal.cols().unwrap(), terminal.rows().unwrap());
    let mut manager = NativeTerminalManager::new(terminal, 2).unwrap();
    let (cursor, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
    history_at(&manager, &cursor, 0, max_bytes, max_rows).unwrap();
    let before = history_at(&manager, &cursor, 1, max_bytes, max_rows).unwrap();
    manager.resize(cols, rows, 11, 19).unwrap();
    let after = history_at(&manager, &cursor, 1, max_bytes, max_rows).unwrap();
    assert_eq!(after.bytes, before.bytes);
}

/// Scroll-region output between READY and the first request leaves the
/// cut deliverable.
#[test]
fn scroll_region_output_after_ready_is_reported_not_misread() {
    fn lease_unrequested_through(mutation: &[u8]) -> Result<usize, NativeStateError> {
        let mut terminal = GhosttyTerminal::new(80, 24).expect("terminal with headroom");
        terminal
            .set_scrollback_max_lines(Some(100_000))
            .expect("row headroom");
        terminal
            .set_scrollback_max_bytes(Some(16 * 1024 * 1024))
            .expect("byte headroom, so nothing prunes");
        terminal
            .set_continuation_max_bytes(CONTINUATION_LIMIT)
            .expect("continuation");
        for row in 0..2_000 {
            terminal.vt_write(format!("history-{row:04}\r\n").as_bytes());
        }
        let limits = BootstrapLimits::default();
        let mut manager = NativeTerminalManager::new(terminal, 2).expect("native manager");
        let (cursor, max_bytes, max_rows) = install_leased_generation(&mut manager, limits);
        manager.vt_write(mutation);
        drain_generation(&manager, &cursor, 0, max_bytes, max_rows)
    }

    let mut plain = Vec::new();
    let mut region = b"\x1b[1;23r\x1b[23;1H".to_vec();
    for row in 0..50 {
        plain.extend_from_slice(format!("plain-{row:02}\r\n").as_bytes());
        region.extend_from_slice(format!("region-{row:02}\r\n").as_bytes());
    }
    region.extend_from_slice(b"\x1b[24;1Hstatus line\x1b[r");

    let control = lease_unrequested_through(&plain);
    assert!(
        matches!(control, Ok(rows) if rows >= 1_500),
        "plain output after READY leaves the cut deliverable: {control:?}"
    );
    let region = lease_unrequested_through(&region);
    assert!(
        matches!(region, Ok(rows) if rows >= 1_500),
        "scroll-region output after READY must leave the cut deliverable, \
             not a different or truncated stream: {region:?}"
    );
}

fn kitty_redraw_terminal() -> anyhow::Result<GhosttyTerminal<'static>> {
    let mut terminal = GhosttyTerminal::new(80, 24)?;
    terminal.set_continuation_max_bytes(CONTINUATION_LIMIT)?;
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
    terminal.resize(80, 24, 8, 16)?;
    Ok(terminal)
}

#[test]
fn repeated_kitty_image_redraws_stay_within_negotiated_history_page_limit() -> anyhow::Result<()> {
    use base64::Engine as _;

    for (w, h, delete_seq, head_prefix) in [
        (
            1000_u32,
            1000_u32,
            "\x1b[2J\x1b[H\x1b_Ga=d,d=A\x1b\\",
            "a=T,f=32,s=1000,v=1000,q=2,c=80",
        ),
        (
            640_u32,
            640_u32,
            "\x1b_Ga=d,d=I,i=1\x1b\\",
            "a=T,i=1,p=1,f=32,s=640,v=640,q=2,c=80",
        ),
    ] {
        let mut terminal = kitty_redraw_terminal()?;
        let rgba = vec![0x80_u8; (w * h * 4) as usize];
        let b64 = base64::engine::general_purpose::STANDARD.encode(&rgba);
        for _ in 0..4 {
            terminal.vt_write(delete_seq.as_bytes());
            let bytes = b64.as_bytes();
            let mut off = 0;
            while off < bytes.len() {
                let end = (off + 4096).min(bytes.len());
                let more = u8::from(end < bytes.len());
                let head = if off == 0 {
                    format!("{head_prefix},m={more}")
                } else {
                    format!("m={more}")
                };
                let mut seq = Vec::with_capacity(head.len() + (end - off) + 6);
                seq.extend_from_slice(b"\x1b_G");
                seq.extend_from_slice(head.as_bytes());
                seq.push(b';');
                seq.extend_from_slice(&bytes[off..end]);
                seq.extend_from_slice(b"\x1b\\");
                terminal.vt_write(&seq);
                off = end;
            }
        }

        let mut ids = Vec::new();
        terminal.kitty_graphics()?.image_ids_into(&mut ids)?;
        assert_eq!(ids.len(), 1, "deleted redraws must not accumulate images");

        let mut manager =
            NativeTerminalManager::new(terminal, 1).map_err(|failure| failure.error)?;
        let (cursor, max_bytes, max_rows) =
            install_leased_generation(&mut manager, BootstrapLimits::default());
        assert!(
            matches!(history_at(&manager, &cursor, 0, max_bytes, max_rows), Ok(only) if only.finish),
            "an image above the 1 MiB default is left out of default history pages"
        );
        assert!(manager.release_generation(&cursor).is_ok());
        let opted_in = BootstrapLimits::clamped(
            phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES,
            phux_protocol::MAX_HISTORY_PAGE_BYTES,
        );
        let (cursor, max_bytes, max_rows) = install_leased_generation(&mut manager, opted_in);
        let image = history_at(&manager, &cursor, 0, max_bytes, max_rows)?;
        assert_eq!(image.rows, 0);
        assert!(!image.finish);
        assert!(
            image.bytes.len() >= (w * h * 4) as usize,
            "history unit holds the current decoded image"
        );
        assert!(history_at(&manager, &cursor, 1, max_bytes, max_rows)?.finish);
    }
    Ok(())
}

/// The narrower the terminal, the more rows an engine may keep in one record. A page that
/// is too small for one is refused; no history ends early as if it were whole.
#[test]
fn a_record_with_too_many_rows_for_a_page_does_not_refuse_the_capture() {
    let mut thin = terminal(10, 4);
    assert!(thin.set_scrollback_max_lines(Some(20_000)).is_ok());
    // So that no engine's own default drops lines.
    assert!(thin.set_scrollback_max_bytes(Some(usize::MAX)).is_ok());
    let Ok(mut manager) = NativeTerminalManager::new(thin, 2) else {
        panic!("a native manager");
    };
    let written: Vec<String> = (0..12_000).map(|row| row.to_string()).collect();
    for row in &written {
        manager.vt_write(format!("{row}\r\n").as_bytes());
    }
    let Some(Ok(held)) = manager.try_terminal().map(lines) else {
        panic!("the terminal's own lines");
    };
    assert!(
        held == written,
        "the terminal dropped lines: {:?}",
        held.first()
    );

    let whole = read_whole(&mut manager, u32::from(u16::MAX));
    assert!(
        matches!(&whole, Ok(lines) if *lines == written),
        "{:?}",
        whole.map(|lines| lines.len())
    );

    let page = phux_protocol::MAX_HISTORY_PAGE_ROWS;
    let paged = read_whole(&mut manager, page);
    let honest = match &paged {
        Ok(lines) => *lines == written,
        Err(error) => matches!(
            error.downcast_ref(),
            Some(NativeStateError::OutOfSpace { required_rows, .. }) if *required_rows > page as usize
        ),
    };
    assert!(honest, "{:?}", paged.map(|lines| lines.len()));
}
