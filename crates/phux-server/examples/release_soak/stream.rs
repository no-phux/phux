//! Per-generation stream checks, free of I/O: wire `seq` contiguity, chunk
//! order, and the producer's `SQ<12 digits>.` content tokens.
//!
//! Under `NativeState` a generation's live bytes are the exact PTY bytes after
//! the bootstrap fence, so inside one generation every token must follow its
//! predecessor by exactly one. The first token of a generation only has to be
//! newer than anything the client saw before (the snapshot covers the rest),
//! and a token cut by the fence is skipped because its `SQ` is in the
//! snapshot.

use phux_protocol::{BootstrapId, ResourceId, StreamId};

/// `SQ` + 12 digits + `.`.
pub(crate) const TOKEN_LEN: usize = 15;

/// One `(stream_id, bootstrap_id)` replica generation as a client sees it.
#[derive(Debug)]
pub(crate) struct Generation {
    pub(crate) terminal_id: ResourceId,
    pub(crate) stream_id: StreamId,
    pub(crate) bootstrap_id: BootstrapId,
    next_seq: u64,
    chunks: u32,
    pub(crate) ready: bool,
    /// Bytes of a token split across `RESOURCE_OUTPUT` frames.
    carry: Vec<u8>,
    /// Newest token this generation delivered.
    last: Option<u64>,
    /// Newest token any earlier generation delivered to this client.
    floor: u64,
}

impl Generation {
    /// A generation from `BOOTSTRAP_BEGIN`; first live output is `base_seq + 1`.
    pub(crate) fn begin(
        terminal_id: ResourceId,
        stream_id: StreamId,
        bootstrap_id: BootstrapId,
        base_seq: u64,
        floor: u64,
    ) -> Result<Self, String> {
        Ok(Self {
            terminal_id,
            stream_id,
            bootstrap_id,
            next_seq: base_seq.checked_add(1).ok_or("base_seq overflow")?,
            chunks: 0,
            ready: false,
            carry: Vec::new(),
            last: None,
            floor,
        })
    }

    pub(crate) fn is(&self, stream_id: StreamId, bootstrap_id: BootstrapId) -> bool {
        self.stream_id == stream_id && self.bootstrap_id == bootstrap_id
    }

    pub(crate) fn chunk(&mut self, chunk_seq: u32) -> Result<(), String> {
        if chunk_seq != self.chunks {
            return Err(format!(
                "bootstrap chunk {chunk_seq} out of order, expected {}",
                self.chunks
            ));
        }
        self.chunks += 1;
        Ok(())
    }

    /// Check one `RESOURCE_OUTPUT`; returns the newest token it completed.
    pub(crate) fn output(&mut self, seq: u64, bytes: &[u8]) -> Result<Option<u64>, String> {
        if !self.ready {
            return Err(format!("live seq {seq} before BOOTSTRAP_READY"));
        }
        if seq != self.next_seq {
            let kind = if seq < self.next_seq {
                "duplicate/reordered"
            } else {
                "gap"
            };
            return Err(format!(
                "wire seq {kind}: expected {}, got {seq}",
                self.next_seq
            ));
        }
        self.next_seq += 1;
        self.scan(bytes)?;
        Ok(self.last)
    }

    /// The newest token seen by this generation or any before it.
    pub(crate) fn high(&self) -> u64 {
        self.last.unwrap_or(self.floor)
    }

    fn scan(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.carry.extend_from_slice(bytes);
        let mut at = 0;
        while let Some(found) = find(&self.carry[at..], b"SQ") {
            let start = at + found;
            if self.carry.len() < start + TOKEN_LEN {
                self.carry.drain(..start);
                return Ok(());
            }
            let value = parse_token(&self.carry[start..start + TOKEN_LEN])?;
            self.accept(value)?;
            at = start + TOKEN_LEN;
        }
        // Keep a trailing `S` that may open the next token.
        let keep = usize::from(self.carry[at..].last() == Some(&b'S'));
        self.carry.drain(..self.carry.len() - keep);
        Ok(())
    }

    fn accept(&mut self, value: u64) -> Result<(), String> {
        match self.last {
            None if value <= self.floor => {
                return Err(format!(
                    "content went backwards across generations: SQ{value} after SQ{}",
                    self.floor
                ));
            }
            Some(prev) if value != prev + 1 => {
                let kind = if value <= prev {
                    "duplicate/reordered"
                } else {
                    "gap"
                };
                return Err(format!("content {kind}: SQ{value} after SQ{prev}"));
            }
            _ => {}
        }
        self.last = Some(value);
        Ok(())
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse_token(token: &[u8]) -> Result<u64, String> {
    let digits = &token[2..TOKEN_LEN - 1];
    if token[TOKEN_LEN - 1] != b'.' || !digits.iter().all(u8::is_ascii_digit) {
        return Err(format!(
            "corrupt content token {:?}",
            String::from_utf8_lossy(token)
        ));
    }
    std::str::from_utf8(digits)
        .ok()
        .and_then(|d| d.parse().ok())
        .ok_or_else(|| "unparseable content token".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generation(floor: u64) -> Generation {
        let mut g = Generation::begin(
            ResourceId::new(7),
            StreamId::new(1).expect("nonzero"),
            BootstrapId::new(1).expect("nonzero"),
            10,
            floor,
        )
        .expect("begin");
        g.ready = true;
        g
    }

    fn tok(n: u64) -> String {
        format!("\x1b[3;1HSQ{n:012}.")
    }

    #[test]
    fn tokens_split_across_frames_and_the_fence() {
        let mut g = generation(5);
        // The fence cut token 6: its tail is live, its `SQ` was not.
        let first = format!("{}{}", &tok(6)[8..], tok(7));
        let joined = format!("{first}{}{}", tok(8), tok(9));
        let (a, b) = joined.as_bytes().split_at(first.len() + 9);
        assert_eq!(g.output(11, a), Ok(Some(7)));
        assert_eq!(g.output(12, b), Ok(Some(9)));
        assert_eq!(g.high(), 9);
    }

    #[test]
    fn trailing_s_waits_for_its_token() {
        let mut g = generation(0);
        assert_eq!(g.output(11, b"xxS"), Ok(None));
        assert_eq!(g.output(12, b"Q000000000001."), Ok(Some(1)));
    }

    #[test]
    fn gaps_duplicates_and_regressions_fail() {
        let mut g = generation(0);
        g.output(11, tok(1).as_bytes()).expect("first");
        assert!(g.output(12, tok(3).as_bytes()).unwrap_err().contains("gap"));
        let mut g = generation(0);
        g.output(11, tok(1).as_bytes()).expect("first");
        assert!(
            g.output(12, tok(1).as_bytes())
                .unwrap_err()
                .contains("duplicate")
        );
        let mut g = generation(9);
        assert!(
            g.output(11, tok(9).as_bytes())
                .unwrap_err()
                .contains("backwards")
        );
        let mut g = generation(0);
        assert!(g.output(12, b"x").unwrap_err().contains("wire seq gap"));
        let mut g = generation(0);
        assert!(
            g.output(11, b"SQ00000000x001.")
                .unwrap_err()
                .contains("corrupt")
        );
    }
}
