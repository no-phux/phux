//! Frames as text, and as the Blood source that holds them.

use phux_core::screen::CellColor;

use super::*;

fn color(c: CellColor) -> String {
    match c {
        CellColor::Default => "-".to_owned(),
        CellColor::Palette { index } => index.to_string(),
        CellColor::Rgb { r, g, b } => format!("{r:02x}{g:02x}{b:02x}"),
    }
}

/// `fg/bg/attributes`. A blank shows no foreground, so it has none here.
fn style(cell: &phux_core::screen::RenderedCell) -> String {
    let s = &cell.style;
    let mut out = String::new();
    let hidden = cell.grapheme.trim().is_empty() && !s.inverse && !s.underline;
    out.push_str(&if hidden { "-".to_owned() } else { color(s.fg) });
    let _ = write!(out, "/{}/", color(s.bg));
    for (on, letter) in [
        (s.bold && !hidden, 'b'),
        (s.faint && !hidden, 'f'),
        (s.italic && !hidden, 'i'),
        (s.underline, 'u'),
        (s.inverse, 'r'),
    ] {
        if on {
            out.push(letter);
        }
    }
    out
}

/// One line of text for each row, then one of its styles as `column style`.
pub(super) fn lines(frame: &RenderedFrame) -> Vec<String> {
    let cursor = frame
        .cursor
        .as_ref()
        .map_or_else(|| "none".to_owned(), |c| format!("{} {}", c.x, c.y));
    let mut out = vec![format!("{} {} cursor {cursor}", frame.cols, frame.rows)];
    for y in 0..frame.rows {
        let (mut text, mut styles, mut last) = (String::new(), String::new(), String::new());
        // Chrome keeps a blank under the right half of a wide character.
        let mut covered = false;
        for x in 0..frame.cols {
            let Some(cell) = frame.cell(y, x) else {
                continue;
            };
            if std::mem::take(&mut covered) {
                continue;
            }
            covered = crate::render::display_width(&cell.grapheme) > 1;
            text.push_str(&cell.grapheme);
            let now = style(cell);
            if cell.grapheme.is_empty() || now == last {
                continue;
            }
            let _ = write!(styles, "{x} {now} ");
            last = now;
        }
        out.push(text);
        out.push(styles.trim_end().to_owned());
    }
    out
}

/// A Blood source file with one function for each frame.
pub(super) fn source(frames: Frames) -> String {
    let mut out = String::from(
        "/// Frames as the Rust client draws them, written by its test `attach::driver::golden`\n\
         /// (`BLOOD_GOLDEN=write`). Do not edit.\n\
         namespace bphux.screen\n",
    );
    for (name, lines) in frames {
        let _ = write!(out, "\npriv fn golden_{name}() -> Vec<str> {{\n    [\n");
        for line in lines {
            out.push_str("        \"");
            for c in line.chars() {
                match c {
                    '\\' | '"' => out.extend(['\\', c]),
                    // Emoji, which this repository keeps out of its files.
                    '\u{1f000}'.. => {
                        let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
                    }
                    _ => out.push(c),
                }
            }
            out.push_str("\",\n");
        }
        out.push_str("    ]\n}\n");
    }
    out
}
