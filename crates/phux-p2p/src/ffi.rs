//! The C interface of blood-p2p's endpoint, and the one place that calls it.
//!
//! The endpoint does no I/O. It takes what came in and the time, and
//! [`Core::poll`] says what has to go out.

use std::marker::PhantomData;

/// The interface this crate was written against (`bp_version`).
const ABI: u32 = 0x0003_0100;

const BUF_TOO_SMALL: i32 = -2;
const FULL: i32 = -4;
const WOULD_BLOCK: i32 = -5;

/// Room for one round of records; grows when one record needs more.
const POLL_BUFFER: usize = 256 * 1024;

unsafe extern "C" {
    fn bp_version() -> u32;
    fn bp_ep_new(
        seed: *const u8,
        seed_len: usize,
        rand: *const u8,
        rand_len: usize,
        cfg: *const u8,
        cfg_len: usize,
        now_secs: u64,
        now_ns: u64,
    ) -> u64;
    fn bp_ep_free(ep: u64) -> i32;
    fn bp_ep_identity(ep: u64, out: *mut u8, out_len: usize) -> i32;
    fn bp_ep_set_relays(ep: u64, urls: *const u8, len: usize, now_ns: u64) -> i32;
    fn bp_ep_set_local_addrs(
        ep: u64,
        addrs: *const u8,
        addrs_len: usize,
        stun: *const u8,
        stun_len: usize,
        now_ns: u64,
    ) -> i32;
    fn bp_ep_refresh_network(ep: u64, reconnect_relay: u32, now_ns: u64) -> i32;
    fn bp_ep_on_udp(
        ep: u64,
        from: *const u8,
        from_len: usize,
        data: *const u8,
        len: usize,
        now_ns: u64,
    ) -> i32;
    fn bp_ep_on_ws_open(ep: u64, relay: u32, now_ns: u64) -> i32;
    fn bp_ep_on_ws_text(ep: u64, relay: u32, text: *const u8, len: usize, now_ns: u64) -> i32;
    fn bp_ep_on_ws_bin(ep: u64, relay: u32, data: *const u8, len: usize, now_ns: u64) -> i32;
    fn bp_ep_on_ws_closed(
        ep: u64,
        relay: u32,
        code: u16,
        reason: *const u8,
        len: usize,
        now_ns: u64,
    ) -> i32;
    fn bp_ep_connect(
        ep: u64,
        peer: *const u8,
        peer_len: usize,
        protocol: *const u8,
        protocol_len: usize,
        expected: *const u8,
        expected_len: usize,
        cfg: *const u8,
        cfg_len: usize,
        timeout_ms: u64,
        now_secs: u64,
        now_ns: u64,
        conn: *mut u8,
        conn_len: usize,
    ) -> i32;
    fn bp_ep_conn_describe(ep: u64, conn: u64, out: *mut u8, out_len: usize) -> i32;
    fn bp_ep_disconnect(ep: u64, conn: u64, reason: u8, abort: u32, now_ns: u64) -> i32;
    fn bp_ep_stream_open(ep: u64, conn: u64) -> i32;
    fn bp_ep_stream_send(
        ep: u64,
        conn: u64,
        stream: u16,
        data: *const u8,
        len: usize,
        now_ns: u64,
    ) -> i32;
    fn bp_ep_stream_close(ep: u64, conn: u64, stream: u16, now_ns: u64) -> i32;
    fn bp_ep_stream_reset(ep: u64, conn: u64, stream: u16, code: u16, now_ns: u64) -> i32;
    fn bp_ep_stream_credit(ep: u64, conn: u64, stream: u16, bytes: u64, now_ns: u64) -> i32;
    fn bp_ep_tick(ep: u64, now_ns: u64) -> i32;
    fn bp_ep_poll(ep: u64, out: *mut u8, len: usize) -> i32;
    fn bp_ep_next_deadline_ns(ep: u64) -> u64;
    fn blood_p2p_thread_enter() -> i32;
    fn blood_p2p_thread_leave();
    fn blood_p2p_last_trap_code() -> i32;
}

/// A call that blood-p2p refused, with its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    /// It said no, with one of its `BP_ERR` codes.
    #[error("blood-p2p refused {call}: {code}")]
    Code {
        /// What was asked.
        call: &'static str,
        /// Its code.
        code: i32,
    },
    /// It stopped inside the call; nothing it holds can be relied on.
    #[error("blood-p2p failed in {0}")]
    Trapped(&'static str),
}

/// Whether bytes were taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sent {
    /// All of them.
    Taken,
    /// None: there is no room until the peer has read more.
    Later,
}

/// One endpoint. It stays on the thread that made it.
pub(crate) struct Core {
    ep: u64,
    buffer: Vec<u8>,
    stays: PhantomData<*const ()>,
}

impl Core {
    /// An endpoint whose id follows from `seed`.
    pub(crate) fn new(
        seed: &[u8; 32],
        config: &[u8],
        secs: u64,
        now: u64,
    ) -> Result<Self, Refused> {
        // SAFETY: takes nothing and only reads a constant.
        let version = unsafe { bp_version() };
        if version != ABI {
            return Err(Refused::Code {
                call: "its version",
                code: i32::try_from(version).unwrap_or(i32::MAX),
            });
        }
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).map_err(|_| Refused::Code {
            call: "random bytes",
            code: 0,
        })?;
        // SAFETY: pairs with the `leave` in `Drop` or below, on this thread, as
        // `Core` is not `Send`. Each pointer is valid for the length beside it.
        let ep = unsafe {
            blood_p2p_thread_enter();
            bp_ep_new(
                seed.as_ptr(),
                seed.len(),
                random.as_ptr(),
                random.len(),
                config.as_ptr(),
                config.len(),
                secs,
                now,
            )
        };
        random.fill(0);
        if ep == 0 {
            // SAFETY: this thread entered above and holds nothing of Blood's.
            unsafe { blood_p2p_thread_leave() };
            return Err(Refused::Code {
                call: "a new endpoint",
                code: 0,
            });
        }
        Ok(Self {
            ep,
            buffer: vec![0; POLL_BUFFER],
            stays: PhantomData,
        })
    }

    /// The id that peers dial: a hash of the public key.
    pub(crate) fn id(&self) -> Result<[u8; 32], Refused> {
        let mut out = [0_u8; 64];
        // SAFETY: `out` is valid for its length and not borrowed elsewhere.
        let code = unsafe { bp_ep_identity(self.ep, out.as_mut_ptr(), out.len()) };
        checked("its identity", code)?;
        let mut id = [0_u8; 32];
        id.copy_from_slice(&out[32..]);
        Ok(id)
    }

    pub(crate) fn set_relays(&mut self, urls: &[u8], now: u64) -> Result<(), Refused> {
        // SAFETY: `urls` is valid for its length during the call.
        let code = unsafe { bp_ep_set_relays(self.ep, urls.as_ptr(), urls.len(), now) };
        checked("the relays", code).map(drop)
    }

    pub(crate) fn set_local(&mut self, all: &[u8], stun: &[u8], now: u64) -> Result<(), Refused> {
        // SAFETY: both slices are valid for their lengths during the call.
        let code = unsafe {
            bp_ep_set_local_addrs(
                self.ep,
                all.as_ptr(),
                all.len(),
                stun.as_ptr(),
                stun.len(),
                now,
            )
        };
        checked("the local addresses", code).map(drop)
    }

    /// This computer moved to another network.
    pub(crate) fn moved(&mut self, now: u64) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        checked("a new network", unsafe {
            bp_ep_refresh_network(self.ep, 1, now)
        })
        .map(drop)
    }

    /// A datagram came. A stranger can send anything, so a refusal is no error.
    pub(crate) fn on_udp(&mut self, from: &[u8], data: &[u8], now: u64) -> Result<(), Refused> {
        // SAFETY: both slices are valid for their lengths during the call.
        let code = unsafe {
            bp_ep_on_udp(
                self.ep,
                from.as_ptr(),
                from.len(),
                data.as_ptr(),
                data.len(),
                now,
            )
        };
        from_outside("a datagram", code)
    }

    pub(crate) fn on_relay_open(&mut self, relay: u32, now: u64) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        checked("an open relay", unsafe {
            bp_ep_on_ws_open(self.ep, relay, now)
        })
        .map(drop)
    }

    pub(crate) fn on_relay_text(
        &mut self,
        relay: u32,
        text: &[u8],
        now: u64,
    ) -> Result<(), Refused> {
        // SAFETY: `text` is valid for its length during the call.
        let code = unsafe { bp_ep_on_ws_text(self.ep, relay, text.as_ptr(), text.len(), now) };
        from_outside("a relay's message", code)
    }

    pub(crate) fn on_relay_bytes(
        &mut self,
        relay: u32,
        data: &[u8],
        now: u64,
    ) -> Result<(), Refused> {
        // SAFETY: `data` is valid for its length during the call.
        let code = unsafe { bp_ep_on_ws_bin(self.ep, relay, data.as_ptr(), data.len(), now) };
        from_outside("a relay's bytes", code)
    }

    pub(crate) fn on_relay_closed(
        &mut self,
        relay: u32,
        code: u16,
        reason: &str,
        now: u64,
    ) -> Result<(), Refused> {
        // SAFETY: `reason` is valid for its length during the call.
        let code =
            unsafe { bp_ep_on_ws_closed(self.ep, relay, code, reason.as_ptr(), reason.len(), now) };
        from_outside("a closed relay", code)
    }

    /// Dial `peer`. A connection that is there already is given again.
    pub(crate) fn connect(
        &mut self,
        peer: &[u8; 32],
        protocol: &str,
        timeout_ms: u64,
        secs: u64,
        now: u64,
    ) -> Result<(u64, bool), Refused> {
        let mut conn = [0_u8; 8];
        // SAFETY: each pointer is valid for the length beside it, and `conn` is
        // borrowed by nobody else.
        let code = unsafe {
            bp_ep_connect(
                self.ep,
                peer.as_ptr(),
                peer.len(),
                protocol.as_ptr(),
                protocol.len(),
                peer.as_ptr(),
                peer.len(),
                [].as_ptr(),
                0,
                timeout_ms,
                secs,
                now,
                conn.as_mut_ptr(),
                conn.len(),
            )
        };
        let there = checked("a dial", code)? == 1;
        Ok((u64::from_le_bytes(conn), there))
    }

    /// End a connection at once, and tell the peer.
    pub(crate) fn disconnect(&mut self, conn: u64, now: u64) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        let code = unsafe { bp_ep_disconnect(self.ep, conn, LOCAL_CLOSE, 1, now) };
        from_outside("the end of a connection", code)
    }

    /// How many of the bytes that were sent the peer has not confirmed.
    pub(crate) fn unconfirmed(&self, conn: u64) -> Result<u64, Refused> {
        let mut out = [0_u8; 128];
        // SAFETY: `out` is valid for its length and borrowed by nobody else.
        let code = unsafe { bp_ep_conn_describe(self.ep, conn, out.as_mut_ptr(), out.len()) };
        from_outside("how a connection is", code)?;
        // The way, its phase, the time there and back, the generation, and then this.
        let count = out.get(18..26).and_then(|bytes| bytes.try_into().ok());
        Ok(count.map_or(0, u64::from_le_bytes))
    }

    pub(crate) fn open(&mut self, conn: u64) -> Result<u16, Refused> {
        // SAFETY: takes only numbers.
        let code = checked("a stream", unsafe { bp_ep_stream_open(self.ep, conn) })?;
        u16::try_from(code).map_err(|_| Refused::Code {
            call: "a stream",
            code,
        })
    }

    pub(crate) fn send(
        &mut self,
        conn: u64,
        stream: u16,
        data: &[u8],
        now: u64,
    ) -> Result<Sent, Refused> {
        // SAFETY: `data` is valid for its length during the call.
        let code =
            unsafe { bp_ep_stream_send(self.ep, conn, stream, data.as_ptr(), data.len(), now) };
        match code {
            FULL | WOULD_BLOCK => Ok(Sent::Later),
            code => checked("bytes", code).map(|_| Sent::Taken),
        }
    }

    pub(crate) fn finish(&mut self, conn: u64, stream: u16, now: u64) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        from_outside("the end of a stream", unsafe {
            bp_ep_stream_close(self.ep, conn, stream, now)
        })
    }

    pub(crate) fn reset(
        &mut self,
        conn: u64,
        stream: u16,
        code: u16,
        now: u64,
    ) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        from_outside("a reset", unsafe {
            bp_ep_stream_reset(self.ep, conn, stream, code, now)
        })
    }

    /// `bytes` were read, so the peer may send as many more.
    pub(crate) fn credit(
        &mut self,
        conn: u64,
        stream: u16,
        bytes: u64,
        now: u64,
    ) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        from_outside("room for more", unsafe {
            bp_ep_stream_credit(self.ep, conn, stream, bytes, now)
        })
    }

    pub(crate) fn tick(&mut self, now: u64) -> Result<(), Refused> {
        // SAFETY: takes only numbers.
        checked("the time", unsafe { bp_ep_tick(self.ep, now) }).map(drop)
    }

    /// The next records, or none when it has nothing more to say.
    pub(crate) fn poll(&mut self) -> Result<&[u8], Refused> {
        loop {
            // SAFETY: `buffer` is valid for its length and borrowed by nobody else.
            let code = unsafe { bp_ep_poll(self.ep, self.buffer.as_mut_ptr(), self.buffer.len()) };
            if code == BUF_TOO_SMALL && self.buffer.len() < 64 * POLL_BUFFER {
                self.buffer.resize(self.buffer.len() * 2, 0);
                continue;
            }
            let len = usize::try_from(checked("what to send", code)?).unwrap_or(0);
            return Ok(self.buffer.get(..len).unwrap_or_default());
        }
    }

    /// When it wants [`Self::tick`], or `None` for never.
    pub(crate) fn deadline(&self) -> Option<u64> {
        // SAFETY: takes only a number.
        let at = unsafe { bp_ep_next_deadline_ns(self.ep) };
        (at != u64::MAX).then_some(at)
    }
}

/// `CloseReason.LocalClose`.
const LOCAL_CLOSE: u8 = 0;

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's alone and never used again, and this
        // is the thread that entered in `new`.
        unsafe {
            bp_ep_free(self.ep);
            blood_p2p_thread_leave();
        }
    }
}

/// A call that stopped inside answers 0 and leaves a record of it.
fn checked(call: &'static str, code: i32) -> Result<i32, Refused> {
    // SAFETY: reads this thread's own record.
    if code == 0 && unsafe { blood_p2p_last_trap_code() } != 0 {
        return Err(Refused::Trapped(call));
    }
    if code < 0 {
        return Err(Refused::Code { call, code });
    }
    Ok(code)
}

/// As [`checked`], where somebody else decides what comes, or where the
/// connection may be gone already: only a failure inside counts.
fn from_outside(call: &'static str, code: i32) -> Result<(), Refused> {
    match checked(call, code) {
        Err(refused @ Refused::Trapped(_)) => Err(refused),
        Ok(_) | Err(Refused::Code { .. }) => Ok(()),
    }
}
