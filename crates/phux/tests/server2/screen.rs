//! What a client was sent of one view.

use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EndWhy;

/// What a view got.
#[derive(Debug, Default)]
pub struct Screen {
    /// Everything since the newest picture, that one included.
    pub bytes: Vec<u8>,
    pub size: Option<wire::Size>,
    pub cuts: u32,
    pub ready: bool,
    pub last: u64,
    pub end: Option<EndWhy>,
}

impl Screen {
    /// How far it is, and the end of it.
    pub fn brief(&self) -> String {
        let tail = String::from_utf8_lossy(&self.bytes[self.bytes.len().saturating_sub(300)..]);
        let (cuts, last, ready, end) = (self.cuts, self.last, self.ready, self.end);
        format!("cuts {cuts}, last {last}, ready {ready}, end {end:?}, ... {tail:?}")
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}
