//! Long sessions, carried by a snapshot and re-wrapped, compared row by row. Both engines phux
//! builds on run them: `EXPECTED` holds what libghostty made of each session.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use std::collections::HashMap;
use std::fmt::Write as _;

use libghostty_vt::Terminal;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::screen::CellWide;
use libghostty_vt::snapshot::FeedDecoder;

const ROOM: usize = 1 << 28;

/// A repeatable source of choices.
struct Dice(u64);

impl Dice {
    const fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % sides
    }

    fn below(&mut self, limit: u16) -> u16 {
        u16::try_from(self.roll(u64::from(limit))).unwrap()
    }

    /// Words, wide characters, clusters and blanks in some style and link, all ended with the line.
    fn line(&mut self, label: &str) -> String {
        let mut line = match self.roll(5) {
            0 => format!("\x1b[{}m", 31 + self.roll(7)),
            1 => format!("\x1b[1;4;38;2;{};{};9m", self.roll(256), self.roll(256)),
            2 => format!("\x1b[48;5;{}m", self.roll(256)),
            _ => String::new(),
        };
        if self.roll(3) == 0 {
            write!(line, "\x1b]8;;https://example.test/{}\x1b\\", self.roll(9)).unwrap();
        }
        write!(line, "{label} ").unwrap();
        for _ in 0..self.roll(20) {
            line += ["ab", "\u{4e2d}", "e\u{301}", "\u{1f600}", "  ", "word"]
                [usize::from(self.below(6))];
        }
        line + "\x1b[m\x1b]8;;\x1b\\\r\n"
    }
}

fn terminal(cols: u16, rows: u16) -> Terminal<'static> {
    let mut terminal = Terminal::new(cols, rows).expect("terminal");
    terminal.set_scrollback_max_bytes(Some(ROOM)).expect("room");
    terminal
}

/// Every row of the terminal with the text, width, style and link of each cell. The blank a wide
/// character leaves when it wraps has that character's look, but not once libghostty re-wrapped it.
fn dump(terminal: &Terminal<'_>, cols: u16, rewrapped: bool) -> Vec<String> {
    let total = u32::try_from(terminal.total_rows().unwrap()).unwrap();
    let row = |y| {
        let mut row = String::new();
        for x in 0..cols {
            let cell = terminal
                .grid_ref(Point::Screen(Coordinate { x, y }))
                .unwrap();
            let (mut text, mut link) = (['\0'; 16], [0; 64]);
            let len = cell.graphemes(&mut text).unwrap();
            row.extend(&text[..len]);
            let len = cell.hyperlink_uri(&mut link).unwrap();
            let link = str::from_utf8(&link[..len]).unwrap();
            let wide = cell.cell().unwrap().wide().unwrap();
            let style = cell.style().unwrap();
            let look = (style.fg_color, style.bg_color, style.bold, style.underline);
            if rewrapped && wide == CellWide::SpacerHead {
                row += "|SpacerHead|";
            } else {
                write!(row, "|{wide:?}{look:?}{link}|").unwrap();
            }
        }
        row
    };
    (0..total).map(row).collect()
}

/// FNV-1a, which does not change between Rust releases.
fn digest(rows: &[String]) -> u64 {
    rows.iter()
        .flat_map(|row| row.bytes().chain(*b"\n"))
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// Carries `from` by snapshot, calling `between` after the visible part and after each older page.
fn carried(
    from: &mut Terminal<'_>,
    mut between: impl FnMut(&mut Terminal<'static>),
) -> Terminal<'static> {
    let mut bytes = Vec::new();
    from.encode_snapshot(&mut bytes).expect("encode");
    let mut decoder = FeedDecoder::new(bytes.len()).expect("decoder");
    decoder.feed(&bytes).expect("feed");
    let mut decoder = decoder.ready().expect("ready");
    let room = decoder.terminal_mut().set_scrollback_max_bytes(Some(ROOM));
    room.expect("room");
    while decoder.next().expect("page").is_some() {
        between(decoder.terminal_mut());
    }
    decoder.into_terminal()
}

/// One session: output, a snapshot, more output, then two other widths.
fn session(seed: u64) -> [u64; 3] {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed + 1));
    let (cols, rows) = (20 + dice.below(100), 5 + dice.below(40));
    let mut source = terminal(cols, rows);
    for i in 0..200 + dice.roll(1500) {
        source.vt_write(dice.line(&format!("old{i}")).as_bytes());
    }
    let mut terminal = carried(&mut source, |_| {});
    assert!(
        dump(&terminal, cols, false) == dump(&source, cols, false),
        "session {seed} as carried"
    );
    for i in 0..dice.roll(500) {
        terminal.vt_write(dice.line(&format!("new{i}")).as_bytes());
    }
    let first = digest(&dump(&terminal, cols, false));
    let resized = [0, 1].map(|_| {
        let cols = 20 + dice.below(100);
        let rows = 5 + dice.below(40);
        terminal.resize(cols, rows, 8, 16).expect("resize");
        digest(&dump(&terminal, cols, true))
    });
    [first, resized[0], resized[1]]
}

const EXPECTED: [[u64; 3]; 16] = [
    [
        0x2dd1_2e5b_578e_015b,
        0x8eb5_9512_6c4b_6572,
        0x17d8_e421_1851_2e52,
    ],
    [
        0x0263_76eb_a987_5654,
        0xbe79_3825_66d4_7028,
        0x1a3a_62d9_0cd3_63bd,
    ],
    [
        0x5ab8_32ba_5ac4_15c3,
        0x8be2_6fb3_f1cb_cd01,
        0x34b5_fd9f_fefd_a9e3,
    ],
    [
        0xa56e_f6f9_2dba_3a03,
        0x981f_0c43_714b_734d,
        0xadd6_4a2d_ef4d_f64f,
    ],
    [
        0x5492_a5ac_06a9_1adb,
        0x8602_694b_05da_0d75,
        0x1d09_53dc_661b_9445,
    ],
    [
        0x4780_9c15_467f_ca90,
        0xf791_b893_1929_717f,
        0x5094_e0af_f448_fe96,
    ],
    [
        0x534f_9757_424e_ae3c,
        0x3b57_b3dc_59fa_0077,
        0xb69e_333c_e26d_54af,
    ],
    [
        0x3a3a_659a_a481_a83e,
        0xec90_b1e3_d499_ee98,
        0x5376_24c2_a976_6207,
    ],
    [
        0x5c13_e253_e9a4_6c16,
        0x1aee_65dd_b97e_3106,
        0x8e1d_9094_c90b_e8e1,
    ],
    [
        0x9d8e_b5bf_78a7_7ded,
        0xe471_c95e_0bbb_096d,
        0xa80d_ff56_0abc_674b,
    ],
    [
        0xbe98_e76b_0688_71a8,
        0xb487_a8e5_fb61_ced2,
        0x59a0_0da9_b2aa_cb04,
    ],
    [
        0x36a8_95a5_44d0_6ba6,
        0x6012_8942_327e_b73b,
        0xcae3_f63b_2121_0551,
    ],
    [
        0xadac_c6a7_229c_6554,
        0xadac_c6a7_229c_6554,
        0xbd9a_0ef2_8d40_3694,
    ],
    [
        0x0ac0_6e8f_ae22_29eb,
        0x5655_a422_f691_f352,
        0x2da0_de7d_d807_1383,
    ],
    [
        0xf253_e294_4480_5084,
        0x56dc_65ef_72ec_04d7,
        0xa053_7476_8cc1_8c83,
    ],
    [
        0x0516_34c4_0748_c2a6,
        0x1334_ca16_f4f9_c5d0,
        0x0f26_4fc2_2406_e930,
    ],
];

#[test]
fn long_sessions_match_libghostty() {
    let found: Vec<[u64; 3]> = (0..EXPECTED.len() as u64).map(session).collect();
    assert_eq!(
        found, EXPECTED,
        "after output, after one resize, after another"
    );
}

/// Output and cleared history between the pages of a snapshot make the engine use pages again. Each
/// row there is one line of this test, so whatever is left has to be a line exactly as written.
#[test]
fn a_page_used_again_has_nothing_of_its_past() {
    const COLS: u16 = 160;
    for seed in 0..12 {
        let mut dice = Dice(0xD1B5_4A32_D192_ED03_u64.wrapping_mul(seed + 1));
        let mut written = HashMap::new();
        let mut line = |label: String| {
            let line = dice.line(&label);
            let mut alone = terminal(COLS, 2);
            alone.vt_write(line.as_bytes());
            written.insert(label, dump(&alone, COLS, false).swap_remove(0));
            line
        };
        let mut source = terminal(COLS, 24);
        for i in 0..4000 {
            source.vt_write(line(format!("old{i}")).as_bytes());
        }
        let (mut page, mut count) = (0, 0);
        let end = carried(&mut source, |terminal| {
            page += 1;
            for _ in 0..page * 131 % 700 {
                terminal.vt_write(line(format!("new{count}")).as_bytes());
                count += 1;
            }
            if page % 5 == 3 {
                terminal.vt_write(b"\x1b[3J");
            }
        });
        let label = |row: &str| -> String {
            let text = row.split('|').step_by(2);
            text.take_while(|cell| !cell.is_empty() && *cell != " ")
                .collect()
        };
        for row in dump(&end, COLS, false) {
            let label = label(&row);
            assert!(
                label.is_empty() || written.get(&label) == Some(&row),
                "session {seed}: {label}"
            );
        }
    }
}
