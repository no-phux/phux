//! What a client got of one view.

use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EndWhy;

/// What a view got.
#[derive(Debug, Default)]
pub struct Screen {
    /// Everything since the newest picture, that one included.
    pub bytes: Vec<u8>,
    pub size: Option<wire::Size>,
    pub(super) format: String,
    pub cuts: u32,
    /// Its output shows only its newest.
    pub(super) is_newest: bool,
    /// The number of the form in which it takes keys and the pointer.
    pub(super) events: u16,
    pub(super) ready: bool,
    pub(super) last: u64,
    pub end: Option<EndWhy>,
}

/// A picture of an output that shows only its newest.
#[derive(Debug)]
pub struct Newest {
    pub stream: StreamId,
    pub version: u64,
    pub format: String,
    pub body: Vec<u8>,
}

impl Screen {
    /// The picture that has just come, if every one is by itself.
    pub(super) fn newest(&self, stream: StreamId) -> Option<Newest> {
        self.is_newest.then(|| Newest {
            stream,
            version: self.last,
            format: self.format.clone(),
            body: self.bytes.clone(),
        })
    }

    /// How far it is, and the end of it.
    pub(super) fn brief(&self) -> String {
        let tail = String::from_utf8_lossy(&self.bytes[self.bytes.len().saturating_sub(300)..]);
        let (cuts, last, ready, end) = (self.cuts, self.last, self.ready, self.end);
        format!("cuts {cuts}, last {last}, ready {ready}, end {end:?}, ... {tail:?}")
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}
