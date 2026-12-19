use super::*;

#[test]
fn secs_to_ms_rejects_nonsense_without_panicking() {
    assert_eq!(secs_to_ms(f64::NAN), 0);
    assert_eq!(secs_to_ms(f64::NEG_INFINITY), 0);
    assert_eq!(secs_to_ms(-3.0), 0);
    assert_eq!(secs_to_ms(f64::INFINITY), 0);
    assert_eq!(secs_to_ms(2.0), 2000);
    assert_eq!(secs_to_ms(0.117), 117);
}

/// Drive a writer over an in-memory sink and hand back the lines.
fn write_lines(
    version: CastVersion,
    header: &CastHeader,
    body: impl FnOnce(&mut CastWriter<Vec<u8>>),
) -> Vec<String> {
    let mut writer = CastWriter::new(Vec::new(), header, version).expect("writer opens");
    body(&mut writer);
    let bytes = writer.finish().expect("writer finishes");
    String::from_utf8(bytes)
        .expect("output is utf-8")
        .lines()
        .map(ToOwned::to_owned)
        .collect()
}

fn header_80x24() -> CastHeader {
    CastHeader {
        cols: 80,
        rows: 24,
        ..CastHeader::default()
    }
}

/// The literal time text of an event line: `0.100` and `0.1` are the same
/// f64, so parsing would erase what these tests check.
fn stamp_of(line: &str) -> String {
    let body = line.strip_prefix('[').expect("event line starts with [");
    let end = body.find(',').expect("event line has a comma");
    body.get(..end).expect("slice is in range").to_owned()
}

fn stamps(lines: &[String]) -> Vec<String> {
    lines.iter().skip(1).map(|line| stamp_of(line)).collect()
}

#[test]
fn header_shape_per_version_omits_unset_keys() {
    let v2 = write_lines(CastVersion::V2, &header_80x24(), |_| {});
    assert_eq!(v2[0], r#"{"version":2,"width":80,"height":24}"#);
    let v3 = write_lines(CastVersion::V3, &header_80x24(), |_| {});
    assert_eq!(v3[0], r#"{"version":3,"term":{"cols":80,"rows":24}}"#);
}

#[test]
fn v2_times_are_absolute_v3_are_intervals() {
    let run = |version| {
        stamps(&write_lines(version, &header_80x24(), |writer| {
            writer.output(Duration::from_millis(100), b"a").expect("a");
            writer.output(Duration::from_millis(500), b"b").expect("b");
            writer.output(Duration::from_millis(900), b"c").expect("c");
        }))
    };
    assert_eq!(run(CastVersion::V2), ["0.100", "0.500", "0.900"]);
    assert_eq!(run(CastVersion::V3), ["0.100", "0.400", "0.400"]);
}

#[test]
fn utf8_split_across_two_chunks_emits_one_intact_char() {
    let bytes = "世".as_bytes();
    let lines = write_lines(CastVersion::V2, &header_80x24(), |writer| {
        writer
            .output(Duration::from_millis(10), &bytes[..2])
            .expect("first half");
        writer
            .output(Duration::from_millis(20), &bytes[2..])
            .expect("second half");
        writer
            .output(Duration::from_millis(30), b"")
            .expect("empty");
    });
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].contains('世'), "{lines:?}");
    assert!(!lines[1].contains('\u{fffd}'), "{lines:?}");
}

#[test]
fn invalid_or_truncated_utf8_becomes_replacement_char() {
    let lines = write_lines(CastVersion::V2, &header_80x24(), |writer| {
        // 0xff can never begin a sequence, so it must not be held back.
        writer
            .output(Duration::from_millis(5), b"a\xffb")
            .expect("chunk");
        // A dangling lead byte is flushed by `finish`.
        writer
            .output(Duration::from_millis(6), &"世".as_bytes()[..2])
            .expect("partial");
    });
    assert!(lines[1].contains("a\u{fffd}b"), "{lines:?}");
    assert!(lines[2].contains('\u{fffd}'), "{lines:?}");
}

#[test]
fn millisecond_timebase_does_not_drift() {
    // 1005 us per event: not a whole millisecond, so an f64 accumulator
    // would visibly wander.
    let lines = write_lines(CastVersion::V2, &header_80x24(), |writer| {
        for k in 0..1000_u64 {
            writer
                .output(Duration::from_micros(k * 1005), b"x")
                .expect("event");
        }
    });
    assert_eq!(lines.len(), 1001, "header plus 1000 events");
    assert_eq!(stamp_of(lines.last().expect("last line")), "1.003");
}

#[test]
fn times_are_monotonic_when_clock_goes_backwards() {
    let lines = write_lines(CastVersion::V3, &header_80x24(), |writer| {
        writer.output(Duration::from_millis(500), b"a").expect("a");
        writer.output(Duration::from_millis(100), b"b").expect("b");
    });
    assert_eq!(stamps(&lines), ["0.500", "0.000"]);
}

#[test]
fn resize_and_exit_event_payloads() {
    let lines = write_lines(CastVersion::V2, &header_80x24(), |writer| {
        writer
            .resize(Duration::from_millis(7), 120, 34)
            .expect("resize");
        writer.exit(Duration::from_millis(9), 130).expect("exit");
    });
    assert_eq!(lines[1], r#"[0.007, "r", "120x34"]"#);
    assert_eq!(lines[2], r#"[0.009, "x", "130"]"#);
}

#[test]
fn read_cast_rejects_v1_and_skips_unknown_codes() {
    let v1 = r#"{"version":1,"width":80,"height":24,"stdout":[]}"#;
    let err = read_cast(v1.as_bytes()).expect_err("v1 is rejected");
    assert!(matches!(err, RecordError::Cast(_)), "{err:?}");

    let v2 = concat!(
        "{\"version\":2,\"width\":80,\"height\":24}\n",
        "[0.100, \"o\", \"a\"]\n",
        "[0.200, \"q\", \"who knows\"]\n",
        "[0.300, \"o\", \"b\"]\n",
    );
    let (header, events) = read_cast(v2.as_bytes()).expect("v2 parses");
    assert_eq!((header.cols, header.rows), (80, 24));
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].time_ms, 100);
    assert_eq!(events[1].time_ms, 300);
    assert_eq!(events[1].data, "b");
}

#[test]
fn read_cast_normalizes_v3_intervals_to_absolute_ms() {
    let v3 = concat!(
        "{\"version\":3,\"term\":{\"cols\":100,\"rows\":30},\"idle_time_limit\":2.0}\n",
        "# a comment line, legal anywhere but line 1\n",
        "[0.100, \"o\", \"a\"]\n",
        "[0.400, \"q\", \"unknown code still advances the clock\"]\n",
        "[1.500, \"x\", \"0\"]\n",
    );
    let (header, events) = read_cast(v3.as_bytes()).expect("v3 parses");
    assert_eq!((header.cols, header.rows), (100, 30));
    assert_eq!(header.idle_time_limit, Some(2.0));
    assert_eq!(
        events.iter().map(|e| e.time_ms).collect::<Vec<_>>(),
        [100, 2000]
    );
    assert_eq!(events[1].code, EventCode::Exit);
}

#[test]
fn array_palette_requires_eight_or_sixteen_colors() -> Result<(), RecordError> {
    for count in [7, 8, 9, 16, 17] {
        let header = serde_json::json!({
            "version": 2, "width": 80, "height": 24,
            "theme": {"fg": "#ffffff", "bg": "000000", "palette": vec!["#123456"; count]}
        });
        let (parsed, _) = read_cast(header.to_string().as_bytes())?;
        let expected = matches!(count, 8 | 16).then(|| vec![[0x12, 0x34, 0x56]; count]);
        assert_eq!(parsed.theme.map(|theme| theme.palette), expected);
    }
    Ok(())
}

#[test]
fn header_and_payload_round_trip_through_the_writer() {
    let theme = CastTheme {
        fg: [0xd0, 0xd0, 0xd0],
        bg: [0x10, 0x20, 0x30],
        palette: (0..16_u8).map(|i| [i, 0x40, 0x50]).collect(),
    };
    let header = CastHeader {
        theme: Some(theme),
        title: Some("a \"quoted\" title".to_owned()),
        timestamp: Some(1_700_000_000),
        ..header_80x24()
    };
    let payload = "\u{1b}[31mred\u{1b}[0m\r\n\u{7}";
    for version in [CastVersion::V2, CastVersion::V3] {
        let lines = write_lines(version, &header, |writer| {
            writer
                .output(Duration::from_millis(1), payload.as_bytes())
                .expect("payload");
        });
        assert!(
            lines[0].contains("\"palette\":\"#004050:#014050:"),
            "palette must be colon-delimited: {}",
            lines[0]
        );
        let (parsed, events) = read_cast(lines.join("\n").as_bytes()).expect("round trip");
        assert_eq!(parsed, header);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, payload);
    }
}
