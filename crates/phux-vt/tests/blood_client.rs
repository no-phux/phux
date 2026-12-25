//! Snapshots for the Blood client's reader, `blood/client/snap/`. `BLOOD_GOLDEN=write` writes the file
//! of the engine this is linked with; otherwise libghostty's has to be what it writes today. Blood's
//! engine moves with its toolchain, so its file is only one the client must be able to read.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use std::fmt::Write as _;
use std::path::PathBuf;

use libghostty_vt::Terminal;
use phux_vt::snapshot::{EncodedSnapshot, SnapshotCaptureLimits};

const LIMITS: SnapshotCaptureLimits = SnapshotCaptureLimits {
    max_bytes: 1 << 24,
    max_record_bytes: 1 << 20,
    max_records: 1 << 10,
    max_rows: usize::MAX,
};

/// What a program wrote before the snapshot, on 24 by 5 cells.
const SCENES: [(&str, &str); 6] = [
    (
        "colors",
        "\x1b]4;1;#102030;208;#405060\x07\x1b]4;2;#ffffff\x07\x1b]104;2\x07\x1b]10;#aabbcc\x07\x1b]11;#223344\x07\
         \x1b[31mone \x1b[1;32mtwo\x1b[0m \x1b[38;5;208mfar \x1b[41mbed\x1b[0m\r\n\
         \x1b[3;4:3;58;5;9mwave\x1b[0m \x1b[38;2;1;2;3;48;2;4;5;6mtrue\x1b[0m\r\n\x1b[44m\x1b[K\x1b[0m",
    ),
    (
        "full screen",
        "shell$ edit\r\nold line\x1b[?1049h\x1b[H\x1b[2J\x1b[?1h\x1b=\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[?1004h\
         \x1b[2;4r\x1b[>5u\x1b[7mtitle\x1b[0m\x1b[3;3Hbody\x1b[2 q",
    ),
    (
        "text",
        "\x1b]0;a title\x07a \u{65e5}\u{672c} e\u{301} \u{1f469}\u{200d}\u{1f680}!\r\n\
         \x1b]8;;https://example.test/a\x1b\\link\x1b]8;;\x1b\\ and \x1b]8;id=x;https://example.test/b\x1b\\more\x1b]8;;\x1b\\\r\n\
         a line that is longer than the screen is wide",
    ),
    (
        "scrolled",
        "1\r\n2\r\n3\r\n4\r\n\x1b[32m5\x1b[0m\r\n6\r\n7\r\n8\r\n\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out",
    ),
    (
        "in the middle",
        "\x1b(0lqk\x1b(B\x1b[3g\x1b[1;7H\x1bH\x1b[2;5H\x1b[35m\x1b7\x1b[4;1H\x1b[4h\x1b[?25l123456789012345678901234\x1b[1;3",
    ),
    (
        "protected",
        "\x1b[1\"qkeep \u{65e5}\x1b7\x1b[0\"q lose\r\n\x1b*0\x1b+0gone \x1b[1\"qsafe\x1bN",
    ),
];

fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for line in bytes.chunks(80) {
        out.push_str("        \"");
        for byte in line {
            write!(out, "{byte:02x}").unwrap();
        }
        out.push_str("\",\n");
    }
    out
}

fn source(engine: &str) -> String {
    let mut out = format!(
        "/// Snapshots that {engine} wrote, and what the program had written.\n\
         /// Written by `crates/phux-vt/tests/blood_client.rs`.\nnamespace bphux.snap\n\n\
         priv fn made_by_{engine}() -> Vec<Made> {{\n    let made: Vec<Made> = []\n"
    );
    for (name, program) in SCENES {
        let mut terminal = Terminal::new(24, 5).unwrap();
        terminal.set_continuation_max_bytes(1 << 16).unwrap();
        terminal.vt_write(program.as_bytes());
        let snapshot = EncodedSnapshot::capture(&mut terminal, LIMITS).unwrap();
        let ready = snapshot.prefix_records.last().unwrap().end;
        write!(
            out,
            "    made.push(Made {{ name: \"{engine}: {name}\", program: unhex([\n{}    ]), snapshot: unhex([\n{}    ]) }})\n",
            hex(program.as_bytes()),
            hex(&snapshot.bytes[..ready]),
        )
        .unwrap();
    }
    out.push_str("    made\n}\n");
    out
}

#[test]
fn the_blood_client_is_given_these_snapshots() {
    let engine = if option_env!("GHOSTTY_DIR").is_some() {
        "blood"
    } else {
        "libghostty"
    };
    let ours = source(engine);
    let path = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join(format!("../../blood/client/snap/{engine}_tests.blood"));
    if std::env::var_os("BLOOD_GOLDEN").is_some() {
        std::fs::write(path, ours).unwrap();
    } else if engine == "libghostty" {
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            ours,
            "run with BLOOD_GOLDEN=write"
        );
    }
}
