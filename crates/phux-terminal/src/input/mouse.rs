//! Wire `MouseEvent` -> libghostty `mouse::Event` plus a per-pane encoder.
//! The wire atoms are libghostty's own types;
//! [`MouseButton::Unknown`] is the wire's "no button" sentinel for motion.

use std::num::NonZeroU16;

use libghostty_vt::{
    Error, Terminal as GhosttyTerminal,
    mouse::{
        Encoder as LgMouseEncoder, EncoderOptions, EncoderSize, Event as LgMouseEvent,
        Position as LgMousePosition,
    },
};
use phux_protocol::input::mouse::{MouseButton, MouseEvent};
use phux_vt::input::ToGhostty as _;

/// libghostty takes `None` for the wire's `Unknown` "no button" sentinel.
const fn option_for_encoder(button: MouseButton) -> Option<MouseButton> {
    match button {
        MouseButton::Unknown => None,
        other => Some(other),
    }
}

/// Build a libghostty `mouse::Event` from a wire `MouseEvent`, downcasting
/// the `f64` surface position to libghostty's `f32`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "libghostty's surface coords are f32"
)]
fn mouse_event_to_libghostty(ev: &MouseEvent) -> Result<LgMouseEvent<'static>, Error> {
    let mut out = LgMouseEvent::new()?;
    out.set_action(ev.action.to_ghostty())
        .set_button(option_for_encoder(ev.button).map(MouseButton::to_ghostty))
        .set_mods(ev.mods.to_ghostty())
        .set_position(LgMousePosition {
            x: ev.x as f32,
            y: ev.y as f32,
        });
    Ok(out)
}

/// Per-pane mouse encoder: tracking mode, format, and motion-dedupe state
/// reflect one pane's terminal.
#[derive(Debug)]
pub struct PerTerminalMouseEncoder(Box<MouseEncoderState>);

#[derive(Debug)]
struct MouseEncoderState {
    encoder: LgMouseEncoder<'static>,
    /// Reusable probe for reading terminal modes without clearing `encoder`'s
    /// motion-deduplication state.
    probe: Option<LgMouseEncoder<'static>>,
    last_options: Option<EncoderOptions>,
    last_geometry: Option<(u16, u16, NonZeroU16, NonZeroU16)>,
    buf: Vec<u8>,
}

impl PerTerminalMouseEncoder {
    /// Construct a new per-pane mouse encoder.
    pub fn new() -> Result<Self, Error> {
        let mut encoder = LgMouseEncoder::new()?;
        encoder.set_track_last_cell(true);
        Ok(Self(Box::new(MouseEncoderState {
            encoder,
            probe: None,
            last_options: None,
            last_geometry: None,
            buf: Vec::with_capacity(32),
        })))
    }

    /// Encode a wire mouse event into PTY bytes, with tracking mode and
    /// format refreshed from `terminal`.
    ///
    /// The encoder converts surface pixels to cells through the grid size
    /// and `cell_px` (docs/protocol.md#input); zero geometry would encode every
    /// event to nothing, so each axis is clamped to at least 1px.
    pub fn encode(
        &mut self,
        event: &MouseEvent,
        terminal: &GhosttyTerminal<'_, '_>,
        cell_px: (u16, u16),
    ) -> Result<&[u8], Error> {
        let options = self.options_from_terminal(terminal)?;
        self.encode_with_options(event, options, terminal.cols()?, terminal.rows()?, cell_px)
    }

    pub(crate) fn options_from_terminal(
        &mut self,
        terminal: &GhosttyTerminal<'_, '_>,
    ) -> Result<EncoderOptions, Error> {
        let probe = match &mut self.0.probe {
            Some(probe) => probe,
            None => self.0.probe.insert(LgMouseEncoder::new()?),
        };
        probe.set_options_from_terminal(terminal);
        probe.options()
    }

    /// Encode from exact terminal-derived mode and geometry snapshots.
    pub fn encode_with_options(
        &mut self,
        event: &MouseEvent,
        options: EncoderOptions,
        cols: u16,
        rows: u16,
        cell_px: (u16, u16),
    ) -> Result<&[u8], Error> {
        let state = &mut *self.0;
        let lg_event = mouse_event_to_libghostty(event)?;
        let cell_width = NonZeroU16::new(cell_px.0).unwrap_or(NonZeroU16::MIN);
        let cell_height = NonZeroU16::new(cell_px.1).unwrap_or(NonZeroU16::MIN);
        if state.last_options != Some(options) {
            state.encoder.set_options(options);
            state.last_options = Some(options);
        }
        let geometry = (cols, rows, cell_width, cell_height);
        if state.last_geometry != Some(geometry) {
            let cell_width = u32::from(cell_width.get());
            let cell_height = u32::from(cell_height.get());
            state.encoder.set_size(EncoderSize {
                screen_width: u32::from(cols).saturating_mul(cell_width),
                screen_height: u32::from(rows).saturating_mul(cell_height),
                cell_width,
                cell_height,
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            })?;
            state.last_geometry = Some(geometry);
        }
        state.buf.clear();
        state.encoder.encode_to_vec(&lg_event, &mut state.buf)?;
        Ok(&state.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::input::key::ModSet;
    use phux_protocol::input::mouse::MouseAction;

    #[test]
    fn mouse_event_to_libghostty_round_trips_fields() {
        let ev = MouseEvent {
            action: MouseAction::Press,
            button: MouseButton::Left,
            mods: ModSet::SHIFT,
            x: 12.5,
            y: 34.25,
        };
        let lg = mouse_event_to_libghostty(&ev).expect("convert");
        assert_eq!(lg.action(), MouseAction::Press.to_ghostty());
        assert_eq!(lg.button(), Some(MouseButton::Left.to_ghostty()));
        assert_eq!(lg.mods(), ModSet::SHIFT.to_ghostty());
        let pos = lg.position();
        assert!((pos.x - 12.5_f32).abs() < f32::EPSILON);
        assert!((pos.y - 34.25_f32).abs() < f32::EPSILON);
        let motion = MouseEvent {
            button: MouseButton::Unknown,
            ..ev
        };
        assert_eq!(
            mouse_event_to_libghostty(&motion)
                .expect("convert")
                .button(),
            None
        );
    }

    /// Without cell geometry libghostty encodes every mouse event to
    /// nothing. Clicks and wheel encode as SGR, zero geometry
    /// clamps to 1px, and an untracked terminal still encodes nothing.
    /// `(modes, button, x, y, cell_px, expected bytes)`.
    type Case = (
        &'static [u8],
        MouseButton,
        f64,
        f64,
        (u16, u16),
        &'static [u8],
    );

    #[test]
    fn mouse_encoding_table() {
        const SGR: &[u8] = b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";
        // Cell (10, 5) at 8x16px cells is surface (80, 80): 1-based (11, 6).
        let cases: [Case; 6] = [
            (
                SGR,
                MouseButton::Left,
                80.0,
                80.0,
                (8, 16),
                b"\x1b[<0;11;6M",
            ),
            (
                SGR,
                MouseButton::Four,
                80.0,
                80.0,
                (8, 16),
                b"\x1b[<64;11;6M",
            ),
            (
                SGR,
                MouseButton::Five,
                80.0,
                80.0,
                (8, 16),
                b"\x1b[<65;11;6M",
            ),
            (
                b"\x1b[?1003h\x1b[?1006h\x1b[?1016h",
                MouseButton::Left,
                82.0,
                83.0,
                (8, 16),
                b"\x1b[<0;82;83M",
            ),
            (
                b"\x1b[?1000h\x1b[?1006h",
                MouseButton::Left,
                10.0,
                5.0,
                (0, 0),
                b"\x1b[<0;11;6M",
            ),
            (b"", MouseButton::Left, 80.0, 80.0, (8, 16), b""),
        ];
        for (modes, button, x, y, cell_px, want) in cases {
            let mut terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
            terminal.vt_write(modes);
            let event = MouseEvent {
                action: MouseAction::Press,
                button,
                mods: ModSet::empty(),
                x,
                y,
            };
            let mut enc = PerTerminalMouseEncoder::new().expect("encoder");
            let got = enc.encode(&event, &terminal, cell_px).expect("encode");
            assert_eq!(got, want, "{button:?} at ({x}, {y}) with {cell_px:?}");
        }
    }

    fn motion_event(button: MouseButton, x: f64, y: f64) -> MouseEvent {
        MouseEvent {
            action: MouseAction::Motion,
            button,
            mods: ModSet::empty(),
            x,
            y,
        }
    }

    #[test]
    fn motion_is_deduplicated_once_per_cell() {
        // Any-event tracking (?1003h) + SGR (?1006h): repeats inside one cell
        // encode to nothing; crossing into a new cell or returning emits again.
        let mut terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        terminal.vt_write(b"\x1b[?1003h\x1b[?1006h");
        let mut enc = PerTerminalMouseEncoder::new().expect("encoder");

        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 80.0, 80.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;11;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 87.0, 95.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 88.0, 95.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;12;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 82.0, 81.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;11;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 83.0, 82.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );

        // Repeated wheel and click events in the same cell are never dropped.
        for _ in 0..2 {
            let wheel = MouseEvent {
                action: MouseAction::Press,
                button: MouseButton::Four,
                mods: ModSet::empty(),
                x: 83.0,
                y: 82.0,
            };
            assert_eq!(
                enc.encode(&wheel, &terminal, (8, 16)).expect("encode"),
                b"\x1b[<64;11;6M"
            );
        }
    }

    #[test]
    fn button_drag_and_x10_motion_deduplicate_per_cell() {
        // Dragging under ?1002h+?1006h deduplicates inside one cell and still
        // emits on cell transition and release.
        let mut terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        terminal.vt_write(b"\x1b[?1002h\x1b[?1006h");
        let mut enc = PerTerminalMouseEncoder::new().expect("encoder");

        let press = MouseEvent {
            action: MouseAction::Press,
            button: MouseButton::Left,
            mods: ModSet::empty(),
            x: 80.0,
            y: 80.0,
        };
        let release = MouseEvent {
            action: MouseAction::Release,
            button: MouseButton::Left,
            mods: ModSet::empty(),
            x: 89.0,
            y: 85.0,
        };
        assert_eq!(
            enc.encode(&press, &terminal, (8, 16)).expect("encode"),
            b"\x1b[<0;11;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Left, 85.0, 85.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Left, 89.0, 85.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<32;12;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Left, 91.0, 86.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );
        assert_eq!(
            enc.encode(&release, &terminal, (8, 16)).expect("encode"),
            b"\x1b[<0;12;6m"
        );

        // X10 cell encoding (?1003h without ?1006h) also deduplicates by cell.
        let mut x10 = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        x10.vt_write(b"\x1b[?1003h");
        let mut x10_enc = PerTerminalMouseEncoder::new().expect("encoder");
        assert!(
            !x10_enc
                .encode(
                    &motion_event(MouseButton::Unknown, 80.0, 80.0),
                    &x10,
                    (8, 16)
                )
                .expect("encode")
                .is_empty()
        );
        assert_eq!(
            x10_enc
                .encode(
                    &motion_event(MouseButton::Unknown, 84.0, 88.0),
                    &x10,
                    (8, 16)
                )
                .expect("encode"),
            b""
        );
        assert!(
            !x10_enc
                .encode(
                    &motion_event(MouseButton::Unknown, 88.0, 88.0),
                    &x10,
                    (8, 16)
                )
                .expect("encode")
                .is_empty()
        );
    }

    #[test]
    fn sgr_pixels_preserves_subcell_motion() {
        let mut terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        terminal.vt_write(b"\x1b[?1003h\x1b[?1016h");
        let mut enc = PerTerminalMouseEncoder::new().expect("encoder");

        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 80.0, 80.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;80;80M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 82.0, 83.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;82;83M"
        );
    }

    #[test]
    fn options_probe_preserves_dedupe_and_mode_or_geometry_changes_reset_it() {
        let mut terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        terminal.vt_write(b"\x1b[?1003h\x1b[?1006h");
        let mut enc = PerTerminalMouseEncoder::new().expect("encoder");

        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 80.0, 80.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;11;6M"
        );
        // Probing terminal options (as snapshot publication does on PTY output)
        // must not clear the encoder's last-cell state when modes did not change.
        let _ = enc.options_from_terminal(&terminal).expect("probe");
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 84.0, 84.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );

        // Changing tracking mode off and back on resets last-cell state while
        // keeping motion deduplication active.
        terminal.vt_write(b"\x1b[?1003l");
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 84.0, 84.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );
        terminal.vt_write(b"\x1b[?1003h");
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 84.0, 84.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b"\x1b[<35;11;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 85.0, 85.0),
                &terminal,
                (8, 16)
            )
            .expect("encode"),
            b""
        );

        // Changing cell geometry resets last-cell state so the next motion emits,
        // and subsequent repeats at the new geometry deduplicate again.
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 100.0, 100.0),
                &terminal,
                (10, 20)
            )
            .expect("encode"),
            b"\x1b[<35;11;6M"
        );
        assert_eq!(
            enc.encode(
                &motion_event(MouseButton::Unknown, 105.0, 110.0),
                &terminal,
                (10, 20)
            )
            .expect("encode"),
            b""
        );
    }
}
