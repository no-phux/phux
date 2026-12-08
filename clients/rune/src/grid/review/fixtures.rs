//! VT torture screens for the terminal review family: each a byte string a
//! program could print, laid out with explicit cursor moves so no line wraps.

use std::fmt::Write as _;

/// One screen: its name and the bytes that draw it after a reset.
pub(super) struct Fixture {
    pub name: &'static str,
    pub bytes: String,
    /// Whether the cursor shows, and whether the pane has the keyboard.
    pub cursor: Option<bool>,
}

/// Text at `row` (1-based), column 1.
fn at(out: &mut String, row: u16, text: &str) {
    let _ = write!(out, "\x1b[{row};1H{text}\x1b[0m");
}

/// `count` characters from `first`, each `gap` apart in the row.
fn range(first: u32, count: u32, gap: &str) -> String {
    (first..first + count)
        .filter_map(char::from_u32)
        .fold(String::new(), |mut out, ch| {
            out.push(ch);
            out.push_str(gap);
            out
        })
}

fn boxes() -> String {
    let mut out = String::new();
    at(&mut out, 1, "Box drawing U+2500-257F, then joined frames");
    for row in 0..4u16 {
        at(
            &mut out,
            2 + row,
            &range(0x2500 + u32::from(row) * 32, 32, " "),
        );
    }
    let frame = [
        "╭──────────────╮ ┏━━━━━━━━━━━━━━┓ ╔══════════════╗ ┌┄┄┄┄┄┄┄┄┄┄┄┄┄┄┐",
        "│ rounded      │ ┃ heavy        ┃ ║ double       ║ ┆ dashed       ┆",
        "├──────┬───────┤ ┣━━━━━━╋━━━━━━━┫ ╠══════╦═══════╣ ├╌╌╌╌╌╌┼╌╌╌╌╌╌╌┤",
        "│ cpu  │ ▁▃▅▇█ │ ┃ mem  ┃ 62%   ┃ ║ net  ║ 4 MB/s║ ┊ disk ┊ 12 GB ┊",
        "╰──────┴───────╯ ┗━━━━━━┻━━━━━━━┛ ╚══════╩═══════╝ └┈┈┈┈┈┈┴┈┈┈┈┈┈┈┘",
        "╒═════╤═════╕ ╓─────╥─────╖ ┍━━━━━┯━━━━━┑ ╱╲╳ ╱╲ ╲╱",
        "╞═════╪═════╡ ╟─────╫─────╢ ┝━━━━━┿━━━━━┥ ╲╱╳ ╲╱ ╱╲",
        "╘═════╧═════╛ ╙─────╨─────╜ ┕━━━━━┷━━━━━┙ ╳╳╳ ◢◣ ◤◥",
    ];
    for (row, line) in (8..).zip(frame) {
        at(&mut out, row, line);
    }
    // A btop-style panel at a 1.3 line height: verticals must join.
    at(&mut out, 18, "┌─ proc ─────────────────────────────┐");
    for row in 19..30 {
        at(
            &mut out,
            row,
            "│ \x1b[38;5;114m██████████\x1b[0m░░░░░░░░░░░░░░░░░░░░░░░░ │",
        );
    }
    at(&mut out, 30, "└────────────────────────────────────┘");
    out
}

fn powerline() -> String {
    let mut out = String::new();
    let seg = |bg: u8, next: Option<u8>, text: &str, sep: char| {
        let tail = next.map_or_else(|| "\x1b[49m".to_owned(), |n| format!("\x1b[48;5;{n}m"));
        format!("\x1b[38;5;231;48;5;{bg}m {text} {tail}\x1b[38;5;{bg}m{sep}")
    };
    at(
        &mut out,
        1,
        "Powerline E0B0-E0B7, Powerline Extra E0B8-E0BF E0D2 E0D4",
    );
    for (row, (open, close)) in (3..).step_by(2).zip([
        ('\u{e0b0}', '\u{e0b2}'),
        ('\u{e0b4}', '\u{e0b6}'),
        ('\u{e0b8}', '\u{e0ba}'),
        ('\u{e0bc}', '\u{e0be}'),
        ('\u{e0d2}', '\u{e0d4}'),
    ]) {
        let left = seg(24, Some(29), "main", open)
            + &seg(29, Some(96), "~/src/phux", open)
            + &seg(96, None, "+2 ~1", open);
        let right = format!(
            "\x1b[38;5;60m{close}\x1b[38;5;231;48;5;60m 12:04 \x1b[38;5;131m{close}\x1b[38;5;231;48;5;131m ✘ 1 \x1b[0m"
        );
        at(&mut out, row, &format!("{left}\x1b[0m   {right}"));
    }
    at(&mut out, 14, &range(0xe0b0, 16, " "));
    at(
        &mut out,
        15,
        "\u{e0d2} \u{e0d4}  thin: \u{e0b1} \u{e0b3} \u{e0b5} \u{e0b7} \u{e0b9} \u{e0bb} \u{e0bd} \u{e0bf}",
    );
    // Stacked rows: a slant must meet the next row's without a seam.
    for row in 17..27 {
        at(
            &mut out,
            row,
            "\x1b[38;5;24m\u{e0b8}\u{e0bc}\u{e0b8}\u{e0bc}\x1b[48;5;24;38;5;214m\u{e0b8}\u{e0bc}\u{e0ba}\u{e0be}\x1b[0m",
        );
    }
    out
}

fn blocks() -> String {
    let mut out = String::new();
    at(
        &mut out,
        1,
        "Blocks U+2580-259F, bars, half-block image, sextants, legacy, octants, braille",
    );
    at(&mut out, 2, &range(0x2580, 32, " "));
    at(
        &mut out,
        3,
        "▁▂▃▄▅▆▇█▇▆▅▄▃▂▁ ▏▎▍▌▋▊▉█ ░▒▓█ \x1b[38;5;75m▁▂▃▅▇█▇▅▃▂▁▁▂▃▅▇\x1b[0m",
    );
    // A half-block image: each cell two pixels, top in fg and bottom in bg.
    for row in 0..8u16 {
        let mut line = String::new();
        for col in 0..96u16 {
            let (r, g, b) = (col * 255 / 95, row * 2 * 255 / 15, 255 - col * 2);
            let low = (row * 2 + 1) * 255 / 15;
            let _ = write!(line, "\x1b[38;2;{r};{g};{b};48;2;{r};{low};{b}m▀");
        }
        at(&mut out, 5 + row, &line);
    }
    at(&mut out, 14, &range(0x1fb00, 60, ""));
    at(&mut out, 15, &range(0x1fb3c, 44, " "));
    at(&mut out, 16, &range(0x1fb68, 56, ""));
    at(&mut out, 17, &range(0x1cd00, 115, ""));
    at(&mut out, 18, &range(0x1cd73, 115, ""));
    at(&mut out, 19, &range(0x2800, 112, ""));
    at(&mut out, 20, &range(0x2870, 112, ""));
    // Stacked full and half blocks must leave no seam between rows.
    for row in 22..28 {
        at(
            &mut out,
            row,
            "\x1b[38;5;208m████▀▀▀▀▄▄▄▄▌▐▌▐\x1b[48;5;24m▀▀▀▀▄▄▄▄\x1b[0m",
        );
    }
    out
}

fn underlines() -> String {
    let mut out = String::new();
    at(&mut out, 1, "Underlines, strikethrough, overline, faint");
    let cases = [
        ("4", "single"),
        ("4:2", "double"),
        ("21", "double (SGR 21)"),
        ("4:3", "curly: undercurl for diagnostics"),
        ("4:4", "dotted"),
        ("4:5", "dashed"),
        ("4:3;58;2;255;85;85", "curly in red (58;2)"),
        ("4:3;58;5;220", "curly in palette 220 (58;5)"),
        ("4:4;58;2;80;160;255", "dotted in blue"),
        ("9", "strikethrough"),
        ("53", "overline"),
        ("2;4:3", "faint curly"),
        ("1;4", "bold single"),
        ("3;4:5", "italic dashed"),
        ("7;4:3", "inverse curly"),
    ];
    for (row, (sgr, label)) in (3..).step_by(2).zip(cases) {
        at(
            &mut out,
            row,
            &format!("{sgr:>20}  \x1b[{sgr}m{label} gypq ÉÅ жщ\x1b[0m  after"),
        );
    }
    at(
        &mut out,
        34,
        "\x1b[4:3mcurl\x1b[4:4m dot\x1b[4:5m dash\x1b[0m split\x1b[4:3mcu\x1b[4:3mrl\x1b[0m",
    );
    out
}

fn scripts() -> String {
    let mut out = String::new();
    at(
        &mut out,
        1,
        "Scripts and fallback: ASCII columns above each line",
    );
    let lines = [
        "0123456789012345678901234567890123456789",
        "café naïve ñandú façade Ærø Łódź",
        "привет мир, съешь же ещё этих мягких",
        "Γειά σου κόσμε, ξεσκεπάζω την ψυχοφθόρα",
        "0123456789012345678901234567890123456789",
        "漢字かなカナ 中文字符 한국어 텍스트",
        "emoji: 😀 👩‍💻 ❤️ 🇺🇸 ✔ ✓ ★ ⏵ ⏎",
        "combining: e\u{301} a\u{308} n\u{303} o\u{332}\u{338}",
        "missing: [\u{378}] [\u{fdd0}]",
        "keys: ⌘ ⌥ ⇧ ⌃ ⎋ ⏎ ⌫ → ← ↑ ↓",
        "math: ∀x∈ℝ: x² ≥ 0 ≠ ∞ ≈ π ∑ ∫",
        // A terminal keeps logical order: each letter in its own column.
        "logical order: ab שלום cd سلام ١٢٣ \u{202e}xyz\u{202c}",
    ];
    for (row, line) in (3..).zip(lines) {
        at(&mut out, row, line);
    }
    out
}

fn palette256() -> String {
    let mut out = String::new();
    at(
        &mut out,
        1,
        "256 colours: 16 ANSI, 6x6x6 cube, 24 greys; bold and faint",
    );
    let swatch = |index: u16| format!("\x1b[48;5;{index}m   \x1b[0m");
    at(&mut out, 3, &(0..16).map(swatch).collect::<String>());
    for row in 0..6u16 {
        let line: String = (0..36).map(|i| swatch(16 + row * 36 + i)).collect();
        at(&mut out, 5 + row, &line);
    }
    at(&mut out, 12, &(232..256).map(swatch).collect::<String>());
    for (row, sgr) in (14..).zip(["", "1;", "2;"]) {
        let line = (0..16).fold(String::new(), |mut line, i| {
            let _ = write!(line, "\x1b[{sgr}38;5;{i}m sample{i:02}\x1b[0m");
            line
        });
        at(&mut out, row, &line);
    }
    out
}

fn cursor(style: u8) -> String {
    let mut out = String::new();
    at(
        &mut out,
        1,
        &format!("DECSCUSR {style}: the cursor sits on the X"),
    );
    at(&mut out, 3, "$ echo Xyz ▀▄ █");
    let _ = write!(out, "\x1b[3;8H\x1b[{style} q");
    out
}

/// Every screen the family paints.
pub(super) fn all() -> Vec<Fixture> {
    const NAMES: [&str; 6] = [
        "cursor-1", "cursor-2", "cursor-3", "cursor-4", "cursor-5", "cursor-6",
    ];
    let still = |name, bytes| Fixture {
        name,
        bytes,
        cursor: None,
    };
    let mut fixtures = vec![
        still("boxes", boxes()),
        still("powerline", powerline()),
        still("blocks", blocks()),
        still("underlines", underlines()),
        still("scripts", scripts()),
        still("palette256", palette256()),
    ];
    for (style, name) in (1..).zip(NAMES) {
        fixtures.push(Fixture {
            name,
            bytes: cursor(style),
            cursor: Some(true),
        });
    }
    fixtures.push(Fixture {
        name: "cursor-unfocused",
        bytes: cursor(2),
        cursor: Some(false),
    });
    fixtures
}
