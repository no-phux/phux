use super::{CursorVisualStyle, GhosttyTerminal, MOUSE_MODES, Mode, Snapshot, SynthesisError};
use std::io::Write as _;

/// The end of a snapshot: SGR reset, cursor position,
/// visibility, style, and the load-bearing mode bits.
///
/// Known, self-healing gaps kept on purpose: the client pen may differ from
/// the server's right after the snapshot, and an off-viewport cursor homes
/// to `ESC[H`. Both reconverge on the next live frame.
pub(super) fn emit_epilogue(
    out: &mut Vec<u8>,
    snapshot: &Snapshot<'_, '_>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    // Reset SGR before cursor placement so the cursor's visual style
    // isn't tainted by the last cell's attributes.
    out.extend_from_slice(b"\x1b[0m");

    // Cursor position.
    if let Some(viewport) = snapshot.cursor_viewport()? {
        write_cup(out, viewport.y, viewport.x);
    } else {
        // No viewport-resident cursor; leave at home.
        out.extend_from_slice(b"\x1b[H");
    }

    // Cursor visibility + visual style.
    if snapshot.cursor_visible()? {
        out.extend_from_slice(b"\x1b[?25h");
    } else {
        out.extend_from_slice(b"\x1b[?25l");
    }
    emit_cursor_style(
        out,
        snapshot.cursor_visual_style()?,
        snapshot.cursor_blinking()?,
    );

    // Alt-screen modes are emitted before the row paint
    // (see [`emit_screen_mode`]), not here.
    emit_mode(out, terminal, Mode::BRACKETED_PASTE, b"2004")?;
    emit_mode(out, terminal, Mode::FOCUS_EVENT, b"1004")?;
    emit_mouse_modes(out, terminal)?;
    Ok(())
}

/// Emit the mouse-reporting DEC modes (tracking level, encoding, and 1007
/// wheel policy). The client routes the wheel from its mirror's mode
/// state, so omitting these after a snapshot turns wheel scrolling in
/// mouse-tracking TUIs into arrow keys.
fn emit_mouse_modes(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    for (mode, code) in MOUSE_MODES {
        emit_mode(out, terminal, mode, code)?;
    }
    Ok(())
}

/// Emit the alt-screen modes (47 / 1047 / 1049), each queried separately.
///
/// Must precede the row paint and cursor restore: `?1049h` clears the alt
/// buffer and saves the cursor on entry.
pub(super) fn emit_screen_mode(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    let modes: [(Mode, &[u8]); 3] = [
        (Mode::ALT_SCREEN_LEGACY, b"47"),
        (Mode::ALT_SCREEN, b"1047"),
        (Mode::ALT_SCREEN_SAVE, b"1049"),
    ];
    // Any of them switched off leaves the alternate screen, so those go first.
    for on in [false, true] {
        for (mode, code) in modes {
            if terminal.mode(mode)? == on {
                emit_mode(out, terminal, mode, code)?;
            }
        }
    }
    Ok(())
}

/// Whether code points join into one character (2027). Must precede the text: the replica may start
/// with either, and would give an emoji other cells than the pane does.
pub(super) fn emit_cluster_mode(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    emit_mode(out, terminal, Mode::GRAPHEME_CLUSTER, b"2027")
}

/// The palette entries that a program changed (OSC 4), and nothing where there are none. Cells name
/// an entry by its number, so without this a client draws them in its own colour.
///
/// Must follow [`emit_screen_mode`]: a client that shows a full-screen program over the normal screen
/// it has skips what comes before.
// ponytail: an entry that a program set to the very colour the pane has for it anyway is not seen as
// changed, so a client with a theme draws its own there. The engines' C interface has no mask of changes.
pub(super) fn emit_palette(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    let (now, usual) = (terminal.color_palette()?, terminal.default_color_palette()?);
    let mut first = true;
    for (index, (now, usual)) in now.0.iter().zip(&usual.0).enumerate() {
        if now == usual {
            continue;
        }
        if std::mem::take(&mut first) {
            // The client may have some that the pane no longer has.
            out.extend_from_slice(b"\x1b]104\x07");
        }
        let _ = write!(
            out,
            "\x1b]4;{index};rgb:{:02x}/{:02x}/{:02x}\x07",
            now.r, now.g, now.b
        );
    }
    Ok(())
}

/// The text, background and cursor colours that a program set (OSC 10, 11 and 12), and nothing where
/// it set none. The defaults of the pane are those of a client's theme: they are never sent, so each
/// client keeps its own.
///
/// Must follow [`emit_screen_mode`], as [`emit_palette`] must.
// ponytail: a colour that a program set to the very one of the theme is not seen as set. The engines'
// C interface has only the colour in effect and the default.
pub(super) fn emit_own_colors(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    let colors = [
        (terminal.fg_color()?, terminal.default_fg_color()?),
        (terminal.bg_color()?, terminal.default_bg_color()?),
        (terminal.cursor_color()?, terminal.default_cursor_color()?),
    ];
    let own = colors.map(|(now, usual)| now.filter(|_| now != usual));
    if own.iter().all(Option::is_none) {
        return Ok(());
    }
    for (code, color) in (10..).zip(own) {
        let _ = match color {
            Some(c) => write!(
                out,
                "\x1b]{code};rgb:{:02x}/{:02x}/{:02x}\x07",
                c.r, c.g, c.b
            ),
            // The client may have one that the pane no longer has.
            None => write!(out, "\x1b]1{code}\x07"),
        };
    }
    Ok(())
}

/// 1-based CUP (`CSI <r+1>;<c+1> H`). Inputs are zero-based.
fn write_cup(out: &mut Vec<u8>, row: u16, col: u16) {
    let r = row.saturating_add(1);
    let c = col.saturating_add(1);
    let _ = write!(out, "\x1b[{r};{c}H");
}

fn emit_cursor_style(out: &mut Vec<u8>, style: CursorVisualStyle, blinking: bool) {
    // DECSCUSR `CSI <n> SP q`: 1/2 block, 3/4 underline, 5/6 bar
    // (blinking/steady). BlockHollow has no encoding; use steady block.
    let code: u8 = match (style, blinking) {
        (CursorVisualStyle::Block, true) => 1,
        (CursorVisualStyle::Underline, true) => 3,
        (CursorVisualStyle::Underline, false) => 4,
        (CursorVisualStyle::Bar, true) => 5,
        (CursorVisualStyle::Bar, false) => 6,
        // Steady block, hollow block, and any future variant — treat as steady block.
        _ => 2,
    };
    let _ = write!(out, "\x1b[{code} q");
}

/// Query `mode` on `terminal`; emit `CSI ? <code> h/l` accordingly.
fn emit_mode(
    out: &mut Vec<u8>,
    terminal: &GhosttyTerminal<'_>,
    mode: Mode,
    code: &[u8],
) -> Result<(), SynthesisError> {
    let on = terminal.mode(mode)?;
    out.extend_from_slice(b"\x1b[?");
    out.extend_from_slice(code);
    out.push(if on { b'h' } else { b'l' });
    Ok(())
}
