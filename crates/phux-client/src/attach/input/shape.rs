//! The shape of the host terminal's cursor: its answer to DECRQSS for
//! DECSCUSR, `ESC P 1 $ r <shape> SP q ST`.

/// `1$r2 q`.
const BODY: usize = 6;

/// Keeps the shape that the host last answered with.
#[derive(Debug, Default)]
pub(super) struct ShapeCapture {
    active: bool,
    body: [u8; BODY],
    len: usize,
    shape: Option<u8>,
}

impl ShapeCapture {
    pub(super) const fn new() -> Self {
        Self {
            active: false,
            body: [0; BODY],
            len: 0,
            shape: None,
        }
    }

    pub(super) const fn begin(&mut self, dcs: bool) {
        self.active = dcs;
        self.len = 0;
    }

    pub(super) fn push(&mut self, b: u8) {
        if !self.active {
            return;
        }
        if let Some(slot) = self.body.get_mut(self.len) {
            *slot = b;
            self.len += 1;
        } else {
            self.active = false;
        }
    }

    pub(super) const fn finish(&mut self) {
        if std::mem::replace(&mut self.active, false)
            && self.len == BODY
            && let [b'1', b'$', b'r', shape @ b'0'..=b'6', b' ', b'q'] = self.body
        {
            self.shape = Some(shape - b'0');
        }
    }

    pub(super) const fn take(&mut self) -> Option<u8> {
        self.shape.take()
    }
}

#[cfg(test)]
mod tests {
    use crate::attach::input::StdinParser;

    #[test]
    fn only_an_answer_about_the_cursor_is_its_shape() {
        for (typed, shape) in [
            (b"\x1bP1$r2 q\x1b\\".as_slice(), Some(2)),
            (b"\x1bP1$r0 q\x1b\\", Some(0)),
            (b"\x1bP1$r6 q\x07", Some(6)),
            (b"\x1bP1$r9 q\x1b\\", None),
            (b"\x1bP1$r22 q\x1b\\", None),
            (b"\x1bP1$r2 \x1b\\", None),
            (b"\x1bP0$r\x1b\\", None),
            (b"\x1bP1$r0;1m\x1b\\", None),
            (b"\x1b]1$r2 q\x1b\\", None),
        ] {
            let mut parser = StdinParser::new();
            for byte in typed {
                assert!(parser.feed(&[*byte]).is_empty(), "{typed:?} is no key");
            }
            assert_eq!(parser.take_cursor_shape(), shape, "{typed:?}");
            assert_eq!(parser.take_cursor_shape(), None, "once");
        }
    }
}
