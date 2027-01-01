//! Random output for the replay tests, the same for the same seed.

pub(super) const GEOMETRIES: [(u16, u16); 3] = [(12, 5), (40, 10), (80, 24)];

/// xorshift64*: deterministic, dependency-free, good enough to pick ops.
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish in `0..n` (`n > 0`).
    pub(super) fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap_or(1)).unwrap_or(0)
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Text fragments: ASCII, wide glyphs (spacer tails), a combining mark, an
/// emoji with a skin-tone modifier, and a hyperlink.
const TEXT: [&str; 9] = [
    "hello",
    "the quick brown fox",
    "\u{6f22}\u{5b57}",
    "e\u{301}",
    "\u{1f600}x",
    "\u{1f44d}\u{1f3fd}",
    "\x1b]8;;https://example.invalid\x1b\\link\x1b]8;;\x1b\\",
    "\ttab",
    "back\x08\x08ck",
];

const SGR: [&str; 16] = [
    "0",
    "1",
    "3",
    "4",
    "7",
    "9",
    "22",
    "31",
    "42",
    "53",
    "38;5;196",
    "48;5;22",
    "38;2;1;2;3",
    "48;2;200;100;50",
    "4:3;58:5:9",
    "21;58:2::7:8:9",
];

/// One random step of a program, as its bytes.
pub(super) fn random_vt(rng: &mut Rng, cols: u16, rows: u16) -> Vec<u8> {
    let row = rng.below(usize::from(rows)) + 1;
    let col = rng.below(usize::from(cols)) + 1;
    let n = rng.below(4) + 1;
    let text = *rng.pick(&TEXT);
    let sgr = *rng.pick(&SGR);
    let top = rng.below(usize::from(rows)) + 1;
    let bottom = (top + rng.below(usize::from(rows))).min(usize::from(rows));
    let seq = match rng.below(26) {
        // Plain and styled text, often wrapping past the right margin.
        0..=4 => format!(
            "\x1b[{sgr}m{text}{}",
            "w".repeat(rng.below(usize::from(cols) * 2))
        ),
        5 => format!("\x1b[{row};{col}H{text}"),
        // Style-only: the same text rewritten in a new pen.
        6 => format!("\x1b[{row};1H\x1b[{sgr}mSAME TEXT\x1b[0m"),
        // Cursor-only changes.
        7 => format!("\x1b[{row};{col}H"),
        8 => (*rng.pick(&[
            "\x1b[?25l",
            "\x1b[?25h",
            "\x1b[?12h",
            "\x1b[?12l",
            "\x1b[3 q",
        ]))
        .to_owned(),
        // Full-screen scroll: every row shifts (and the viewport moves).
        9 => format!("\x1b[{rows};1H{}", "\r\nscrolled".repeat(n)),
        // Region scroll, both directions, then reset the margins.
        10 => format!(
            "\x1b[{top};{bottom}r\x1b[{bottom};1H{}\x1b[r",
            "\nregion".repeat(n)
        ),
        11 => format!("\x1b[{top};{bottom}r\x1b[{n}S\x1b[r"),
        12 => format!("\x1b[{top};{bottom}r\x1b[{n}T\x1b[r"),
        13 => format!("\x1b[{row};1H\x1b[{n}L"),
        14 => format!("\x1b[{row};1H\x1b[{n}M"),
        15 => format!("\x1b[{row};{col}H\x1b[{sgr}m\x1b[{n}@\x1b[{n}P\x1b[{n}X"),
        // Clears, including a colored erase (background color erase).
        16 => format!(
            "\x1b[{row};{col}H\x1b[{sgr}m{}",
            rng.pick(&[
                "\x1b[J", "\x1b[1J", "\x1b[2J", "\x1b[3J", "\x1b[K", "\x1b[1K", "\x1b[2K"
            ])
        ),
        // Alternate screen switches.
        17 => (*rng.pick(&[
            "\x1b[?1049h",
            "\x1b[?1049l",
            "\x1b[?47h",
            "\x1b[?47l",
            "\x1b[?1047h",
            "\x1b[?1047l",
        ]))
        .to_owned(),
        // Palette and default colors: terminal-wide changes.
        18 => (*rng.pick(&[
            "\x1b]4;196;rgb:12/34/56\x1b\\",
            "\x1b]4;22;rgb:ff/00/ff\x1b\\",
            "\x1b]104\x1b\\",
            "\x1b]10;rgb:aa/bb/cc\x1b\\",
            "\x1b]11;rgb:01/02/03\x1b\\",
            "\x1b[?5h",
            "\x1b[?5l",
        ]))
        .to_owned(),
        19 => "\x1b#8".to_owned(),
        20 => "\x1bc".to_owned(),
        // Mode bits that ride in the epilogue.
        21 => (*rng.pick(&[
            "\x1b[?2004h",
            "\x1b[?2004l",
            "\x1b[?1000h",
            "\x1b[?1006h",
            "\x1b[?1004h",
        ]))
        .to_owned(),
        22 => (*rng.pick(&["\x1b[?7l", "\x1b[?7h", "\x1b[4h", "\x1b[4l"])).to_owned(),
        23 => format!("\x1b7\x1b[{top};{bottom}r\x1b[?6h\x1b[{n};1Horigin\x1b[?6l\x1b[r\x1b8"),
        24 => format!("\x1b[{row};{col}H\x1b[{sgr}m{text}\x1b[0m\r\n"),
        _ => format!("\x1b[{row};{col}H\x1bD\x1bM\x1bE"),
    };
    seq.into_bytes()
}
