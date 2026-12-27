//! A block that shows a text and not a screen.

/// Most of a text that is kept. The rest is left out.
const MOST: usize = 4 << 20;

/// The newest text of a block, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    format: &'static str,
    bytes: Vec<u8>,
}

impl Text {
    /// The begin of one in `format`, if that is one of `texts`.
    pub(super) fn begin(format: &str, texts: &'static [&'static str]) -> Option<Self> {
        let format = texts.iter().copied().find(|text| *text == format)?;
        let bytes = Vec::new();
        Some(Self { format, bytes })
    }

    pub(super) fn write(&mut self, part: &[u8]) {
        let room = MOST.saturating_sub(self.bytes.len());
        self.bytes.extend_from_slice(&part[..part.len().min(room)]);
    }

    /// What it is written in, of the formats that were asked for.
    #[must_use]
    pub const fn format(&self) -> &'static str {
        self.format
    }

    /// It, with a mark for each byte that is no letter.
    #[must_use]
    pub fn words(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.bytes)
    }
}
