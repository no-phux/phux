//! The QR code of a link, as large as the terminal has room for.

/// Print the QR of `link` scaled to the terminal; `false` after warning that
/// it could not be rendered.
pub(super) fn print_camera_qr(link: &str) -> bool {
    let columns = stdout_columns();
    let scale = columns.map_or(1, |columns| qr_scale_that_fits(link, columns));
    match render_qr_scaled(link, scale) {
        Ok(art) => {
            let width = art_width(&art);
            outln!("Scan to pair (module scale {scale}, {width} columns). The code must not wrap.");
            if let Some(columns) = columns
                && width > usize::from(columns)
            {
                warn!(
                    "pair: the QR is {width} columns and the terminal is {columns}; widen the window or it will not scan"
                );
            }
            outln!();
            out!("{art}");
            outln!();
            true
        }
        Err(err) => {
            warn!("pair: {err}");
            false
        }
    }
}

pub(super) fn stdout_columns() -> Option<u16> {
    use std::io::IsTerminal;
    let stdout = std::io::stdout();
    if !stdout.is_terminal() {
        return None;
    }
    rustix::termios::tcgetwinsize(&stdout)
        .ok()
        .and_then(|size| (size.ws_col > 0).then_some(size.ws_col))
}

/// Largest module scale in 1..=3 whose rendered width fits `columns`.
pub(super) fn qr_scale_that_fits(payload: &str, columns: u16) -> u32 {
    for scale in [3, 2, 1] {
        let Ok(art) = render_qr_scaled(payload, scale) else {
            return 1;
        };
        if art_width(&art) <= usize::from(columns) {
            return scale;
        }
    }
    1
}

pub(super) fn art_width(art: &str) -> usize {
    art.lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0)
}

/// Render `payload` as a Unicode half-block QR (`Dense1x2`) with a quiet
/// zone. `scale` is the module size in terminal cells on each axis (1 is the
/// historical size). Encode failure is the rare payload past QR's ~2.9 KB.
pub(super) fn render_qr_scaled(payload: &str, scale: u32) -> Result<String, String> {
    use qrcode::QrCode;
    use qrcode::render::unicode;

    let scale = scale.clamp(1, 3);
    QrCode::new(payload.as_bytes())
        .map(|code| {
            code.render::<unicode::Dense1x2>()
                .quiet_zone(true)
                .module_dimensions(scale, scale)
                .build()
        })
        .map_err(|err| format!("could not encode pairing QR: {err}"))
}
