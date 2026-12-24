//! Stateful read boundaries, mouse, focus, paste, and recovery behavior.
use super::*;

#[test]
fn mouse_reports_decode() {
    use MouseAction::{Motion, Press, Release};
    use MouseButton::{Five, Four, Left, Middle, Right, Unknown};
    let shift_alt_ctrl = ModSet::SHIFT | ModSet::ALT | ModSet::CTRL;
    #[allow(clippy::type_complexity, reason = "test table")]
    let cases: &[(&[u8], MouseAction, MouseButton, ModSet, f64, f64)] = &[
        // SGR: 1-indexed cells become 0-indexed coordinates.
        (b"\x1b[<0;5;3M", Press, Left, ModSet::empty(), 4.0, 2.0),
        (b"\x1b[<0;5;3m", Release, Left, ModSet::empty(), 4.0, 2.0),
        (b"\x1b[<2;1;1M", Press, Right, ModSet::empty(), 0.0, 0.0),
        (b"\x1b[<1;1;1M", Press, Middle, ModSet::empty(), 0.0, 0.0),
        (b"\x1b[<32;10;5M", Motion, Left, ModSet::empty(), 9.0, 4.0),
        (b"\x1b[<35;1;1M", Motion, Unknown, ModSet::empty(), 0.0, 0.0),
        (b"\x1b[<64;1;1M", Press, Four, ModSet::empty(), 0.0, 0.0),
        (b"\x1b[<65;1;1M", Press, Five, ModSet::empty(), 0.0, 0.0),
        (b"\x1b[<28;1;1M", Press, Left, shift_alt_ctrl, 0.0, 0.0),
        // X10 raw bytes: every value offset by 32; a release names no button.
        (
            b"\x1b[M\x20\x21\x21",
            Press,
            Left,
            ModSet::empty(),
            0.0,
            0.0,
        ),
        (
            b"\x1b[M\x23\x25\x23",
            Release,
            Unknown,
            ModSet::empty(),
            4.0,
            2.0,
        ),
        (b"\x1b[M\x24\x21\x21", Press, Left, ModSet::SHIFT, 0.0, 0.0),
        // A high payload byte is data, not a new sequence.
        (
            b"\x1b[M\x20\x21\xff",
            Press,
            Left,
            ModSet::empty(),
            0.0,
            222.0,
        ),
        // urxvt-1015: decimal params, button offset by 32.
        (b"\x1b[32;5;3M", Press, Left, ModSet::empty(), 4.0, 2.0),
        (b"\x1b[35;5;3M", Release, Unknown, ModSet::empty(), 4.0, 2.0),
        (b"\x1b[96;1;1M", Press, Four, ModSet::empty(), 0.0, 0.0),
    ];
    for &(input, action, button, mods, x, y) in cases {
        let ev = one_mouse(input);
        assert_eq!(
            (ev.action, ev.button, ev.mods),
            (action, button, mods),
            "{input:?}"
        );
        assert!((ev.x - x).abs() < f64::EPSILON && (ev.y - y).abs() < f64::EPSILON);
    }
}

/// A drag ends with the release of the button that began it, and X10 and
/// urxvt reports do not say which that is. Copy mode kept the keyboard after
/// such a drag.
#[test]
fn an_old_release_names_the_button_that_was_held() {
    let releases = |reports: &[u8]| -> Vec<MouseButton> {
        StdinParser::new()
            .feed(reports)
            .iter()
            .filter_map(|event| match event {
                InputEvent::Mouse(m) if m.action == MouseAction::Release => Some(m.button),
                _ => None,
            })
            .collect()
    };
    let (left, right) = (MouseButton::Left, MouseButton::Right);
    // Press, drag, release; and a second release, of nothing.
    let x10 = b"\x1b[M\x20\x21\x21\x1b[M\x40\x22\x21\x1b[M\x23\x22\x21\x1b[M\x23\x22\x21";
    assert_eq!(releases(x10), [left, MouseButton::Unknown]);
    assert_eq!(releases(b"\x1b[34;5;3M\x1b[35;5;3M"), [right]);
    // A wheel turn while the button is down holds nothing of its own.
    let wheel = b"\x1b[M\x20\x21\x21\x1b[M\x60\x21\x21\x1b[M\x23\x22\x21";
    assert_eq!(releases(wheel), [left]);
    // Motion with no button held means that a release was missed.
    let missed = b"\x1b[M\x20\x21\x21\x1b[M\x43\x21\x21\x1b[M\x23\x22\x21";
    assert_eq!(releases(missed), [MouseButton::Unknown]);
}

#[test]
fn focus_reports_decode() {
    for (input, expected) in [
        (b"\x1b[I", FocusEvent::Gained),
        (b"\x1b[O", FocusEvent::Lost),
    ] {
        assert!(matches!(one_event(input), InputEvent::Focus(f) if f == expected));
    }
}

#[test]
fn bracketed_paste_keeps_its_payload_verbatim() {
    for payload in [
        b"hello world".as_slice(),
        b"red\x1b[31mthing\x1b[0mend",
        b"a\x1bb",
    ] {
        let mut framed = b"\x1b[200~".to_vec();
        framed.extend_from_slice(payload);
        framed.extend_from_slice(b"\x1b[201~");
        let paste = one_paste(&framed);
        assert_eq!(paste.data, payload);
        assert_eq!(paste.trust, PasteTrust::Trusted);
    }
}

/// A read boundary can fall anywhere; splitting must not change the events.
#[test]
fn every_read_split_decodes_like_one_read() {
    let inputs: &[&[u8]] = &[
        b"\x1b[1;5A",
        b"\x1b[<0;5;3M",
        b"\x1b[M\x20\x21\x21",
        b"\x1b[97;1:1:97:769u",
        "😀".as_bytes(),
        b"\x1b[200~if true; then\r\n\tprintf 'hi'\n\nfi\n\x1b[201~",
    ];
    for input in inputs {
        let whole = StdinParser::new().feed(input);
        for split in 1..input.len() {
            let mut p = StdinParser::new();
            let mut evs = p.feed(&input[..split]);
            evs.extend(p.feed(&input[split..]));
            assert_eq!(evs, whole, "input {input:?} split at {split}");
            assert!(is_ground(&p));
        }
    }
}

#[test]
fn malformed_or_unknown_sequences_drop_and_recover() {
    // An over-long CSI is abandoned; the parser must not stay stuck in it.
    let mut overlong = b"\x1b[".to_vec();
    overlong.extend(std::iter::repeat_n(b'1', 300));
    let mut p = StdinParser::new();
    p.feed(&overlong);
    assert!(is_ground(&p));

    for input in [
        b"\x1b[1;2z".as_slice(),
        b"\x1b[u",
        // A two-param urxvt-shaped report, an unknown `~` key, and a
        // focus letter carrying params all drop.
        b"\x1b[5;3M",
        b"\x1b[99~",
        b"\x1b[1I",
        b"\x1b]0;title\x07",
        b"\x1bP1$rdata\x1b\\",
    ] {
        let mut p = StdinParser::new();
        assert!(p.feed(input).is_empty(), "input {input:?}");
        assert!(is_ground(&p), "input {input:?}");
    }
}

#[test]
fn a_lone_esc_waits_for_flush_and_a_partial_csi_does_not_arm_the_timer() {
    let mut p = StdinParser::new();
    assert_eq!(p.flush_after(), None);
    assert!(p.feed(b"\x1b").is_empty(), "bare ESC must wait for flush");
    assert!(p.flush_after().is_some());
    let flushed = p.flush();
    assert!(matches!(&flushed[..], [InputEvent::Key(k)] if k.key == PhysicalKey::Escape));
    assert!(is_ground(&p));

    // ESC ESC: the first is a complete Escape, the second still waits.
    let evs = p.feed(b"\x1b\x1b");
    assert!(matches!(&evs[..], [InputEvent::Key(k)] if k.key == PhysicalKey::Escape));
    assert!(p.flush_after().is_some());
    // ... and a following byte turns it into an Alt chord.
    let evs = p.feed(b"x");
    assert!(matches!(&evs[..], [InputEvent::Key(k)] if k.mods == ModSet::ALT));

    // A partial CSI neither arms the timer nor yields to a flush.
    assert!(p.feed(b"\x1b[1;").is_empty());
    assert_eq!(p.flush_after(), None);
    assert!(p.flush().is_empty());
    assert_eq!(p.feed(b"5A").len(), 1);
}

/// A host without the kitty protocol sends Alt+Shift+O as `ESC O`, which is
/// also how a function key begins. Alt+Shift+P and X begin a string, which
/// took every key up to the next Escape.
#[test]
fn an_alt_chord_that_could_open_a_sequence_is_a_key_after_a_pause() {
    for opener in b"OPX[]^_".iter().copied() {
        let mut p = StdinParser::new();
        assert!(p.feed(&[0x1B, opener]).is_empty());
        assert!(p.flush_after().is_some());
        let mut events = p.flush();
        assert!(is_ground(&p));
        events.extend(p.feed(b","));
        let [InputEvent::Key(chord), InputEvent::Key(comma)] = &events[..] else {
            panic!("ESC {:?}: {events:?}", char::from(opener));
        };
        let base = one_key(&[opener]);
        assert_eq!((chord.key, chord.mods), (base.key, base.mods | ModSet::ALT));
        assert_eq!(comma.text.as_deref(), Some(","));
    }
}

/// Whoever types fast has the next key in before the pause.
#[test]
fn a_key_close_behind_an_alt_chord_that_could_open_a_string_is_typed() {
    for opener in b"OPX]^_".iter().copied() {
        let mut p = StdinParser::new();
        let events = p.feed(&[0x1B, opener, b',']);
        assert!(is_ground(&p), "ESC {:?}", char::from(opener));
        let [InputEvent::Key(chord), InputEvent::Key(comma)] = &events[..] else {
            panic!("ESC {:?}: {events:?}", char::from(opener));
        };
        assert!(chord.mods.contains(ModSet::ALT));
        assert_eq!(comma.text.as_deref(), Some(","));
    }
}

/// What a terminal answers is still no typing.
#[test]
fn the_answers_of_a_terminal_type_nothing() {
    for answer in [
        "P1$r2 q",
        "P0$r",
        "P1+r544e=787465726d",
        "P0+r",
        "P1$u1;1;1;@;@;@;0;2;@;BB%5%5",
        "P2$u9/17/25",
        "P1$s0",
        "P0!u%5",
        "P1!~0000",
        "P>|foot(1.29)",
        "P!|00000000",
        "P@kitty-cmd{\"ok\": true}",
        "P$r0m",
        "P+r",
        "P",
        "]4;1;rgb:cccc/0000/0000",
        "]10;rgb:ffff/ffff/ffff",
        "]11;rgb:0000/0000/0000",
        "]12;rgb:ffff/ffff/ffff",
        "]21;foreground=rgb:ff/ff/ff",
        "]52;c;aGk=",
        "]99;i=1:p=?;a=report",
        "]1337;ReportCellSize=17.0;8.0",
        "]5522;type=read:status=OK",
        "]LIcon",
        "]lwindow title",
        "_Gi=1;OK",
        "_25a1;s;fmt=glyf",
    ] {
        for end in ["\x07", "\x1b\\"] {
            let mut p = StdinParser::new();
            assert!(
                p.feed(format!("\x1b{answer}{end}").as_bytes()).is_empty(),
                "{answer}"
            );
            assert!(is_ground(&p), "{answer}");
        }
    }
}

/// Alt+Shift+P and a digit close behind it look like an answer about a
/// setting, and an answer must not be typed. A pause tells them apart, and
/// the next Escape gives the keyboard back.
#[test]
fn a_digit_close_behind_an_alt_chord_is_taken_for_an_answer() {
    let mut p = StdinParser::new();
    assert!(p.feed(b"\x1bP1").is_empty());
    assert_eq!(p.flush_after(), None);
    p.feed(b"\x1b\\");
    assert_eq!(p.feed(b"1").len(), 1);

    let mut p = StdinParser::new();
    p.feed(b"\x1bP");
    let mut events = p.flush();
    events.extend(p.feed(b"1"));
    assert_eq!(events.len(), 2);
}

#[test]
fn the_wait_after_an_esc_depends_on_the_terminal() {
    let after = |parser: StdinParser, bytes: &[u8]| {
        let mut parser = parser;
        assert!(parser.feed(bytes).is_empty(), "{bytes:?}");
        parser.flush_after().map(|wait| wait.as_millis())
    };
    let new = StdinParser::new;
    assert_eq!(after(new(), b"\x1b"), Some(10));
    assert_eq!(after(new().over_link(true), b"\x1b"), Some(50));
    for opener in [b"\x1bO", b"\x1bP", b"\x1bX", b"\x1b["] {
        assert_eq!(after(new(), opener), Some(100));
        assert_eq!(after(new().over_link(true), opener), Some(100));
        assert_eq!(
            after(new().asked_kitty(), &[b"\x1b[?5u", &opener[..]].concat()),
            Some(100)
        );
    }
    assert_eq!(after(new().asked_kitty(), b"\x1b[?5u\x1b"), Some(100));
    // Flags that leave Escape a bare ESC, and an answer to somebody else.
    assert_eq!(after(new().asked_kitty(), b"\x1b[?4u\x1b"), Some(10));
    assert_eq!(after(new(), b"\x1b[?5u\x1b"), Some(10));
}

/// A script and a key map type a plain Escape, whatever the terminal has.
#[test]
fn a_plain_escape_is_one_after_a_pause_in_a_kitty_terminal() {
    let mut p = StdinParser::new().asked_kitty();
    assert!(p.feed(b"\x1b[?5u\x1b").is_empty());
    let mut events = p.flush();
    events.extend(p.feed(b"j"));
    let [InputEvent::Key(escape), InputEvent::Key(j)] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(
        (escape.key, escape.mods),
        (PhysicalKey::Escape, ModSet::empty())
    );
    assert_eq!((j.text.as_deref(), j.mods), (Some("j"), ModSet::empty()));
}

/// The attach loop feeds one retained buffer: `feed_into` and `flush_into`
/// must append, or a batch loses every event before the last read.
#[test]
fn feed_into_and_flush_into_append() {
    let mut p = StdinParser::new();
    let mut out = Vec::new();
    p.feed_into(b"ab", &mut out);
    p.feed_into(b"c\x1b", &mut out);
    p.flush_into(&mut out);
    assert_eq!(out.len(), 4);
    assert!(matches!(&out[3], InputEvent::Key(k) if k.key == PhysicalKey::Escape));
}
