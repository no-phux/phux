//! The bytes that go in and out of blood-p2p's endpoint.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// What the endpoint wants done, or has to tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Record<'a> {
    RelayDial {
        relay: u32,
        url: &'a str,
    },
    RelayText {
        relay: u32,
        text: &'a str,
    },
    RelayBytes {
        relay: u32,
        data: &'a [u8],
    },
    RelayClose {
        relay: u32,
    },
    Udp {
        to: SocketAddr,
        data: &'a [u8],
    },
    Connected {
        conn: u64,
        peer: [u8; 32],
        mode: u8,
        dialed: bool,
        protocol: &'a str,
    },
    Disconnected {
        conn: u64,
        reason: u8,
        timed_out: bool,
    },
    Path {
        conn: u64,
        mode: u8,
        rtt_ms: u64,
    },
    Opened {
        conn: u64,
        stream: u16,
    },
    Data {
        conn: u64,
        stream: u16,
        data: &'a [u8],
    },
    Finished {
        conn: u64,
        stream: u16,
    },
    Reset {
        conn: u64,
        stream: u16,
        code: u16,
    },
    RelayStatus {
        state: u8,
        error: u8,
        url: &'a str,
    },
    /// One that phux has no use for: its pairing, or the next wake-up.
    Other,
}

/// Splits what one poll gave. `None` stands for a record that can't be read.
pub(crate) fn records(mut bytes: &[u8]) -> impl Iterator<Item = Option<Record<'_>>> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let mut all = Reader(bytes);
        let record = all
            .u8()
            .and_then(|kind| {
                let len = usize::try_from(all.u32()?).ok()?;
                Some((kind, all.take(len)?))
            })
            .and_then(|(kind, payload)| record(kind, Reader(payload)));
        bytes = if record.is_some() { all.0 } else { &[] };
        Some(record)
    })
}

fn record(kind: u8, mut r: Reader<'_>) -> Option<Record<'_>> {
    Some(match kind {
        1 => Record::RelayDial {
            relay: r.u32()?,
            url: r.rest_text()?,
        },
        2 => Record::RelayText {
            relay: r.u32()?,
            text: r.rest_text()?,
        },
        3 => Record::RelayBytes {
            relay: r.u32()?,
            data: r.0,
        },
        4 => Record::RelayClose { relay: r.u32()? },
        5 => {
            let to = r.addr()?;
            // The address to send from. There is one socket for each family.
            if *r.0.first()? == 0 {
                r.u8()?;
            } else {
                r.addr()?;
            }
            Record::Udp { to, data: r.0 }
        }
        7 => {
            let (conn, peer) = (r.u64()?, r.array()?);
            let (mode, dialed) = (r.u8()?, r.u8()? != 0);
            r.take(2)?;
            Record::Connected {
                conn,
                peer,
                mode,
                dialed,
                protocol: r.rest_text()?,
            }
        }
        8 => {
            let conn = r.u64()?;
            r.take(32)?;
            let reason = r.u8()?;
            r.u8()?;
            Record::Disconnected {
                conn,
                reason,
                timed_out: r.u8()? != 0,
            }
        }
        9 => Record::Path {
            conn: r.u64()?,
            mode: r.u8()?,
            rtt_ms: r.u64()?,
        },
        10 => Record::Opened {
            conn: r.u64()?,
            stream: r.u16()?,
        },
        11 => Record::Data {
            conn: r.u64()?,
            stream: r.u16()?,
            data: r.0,
        },
        12 => Record::Finished {
            conn: r.u64()?,
            stream: r.u16()?,
        },
        13 => Record::Reset {
            conn: r.u64()?,
            stream: r.u16()?,
            code: r.u16()?,
        },
        17 => {
            r.u32()?;
            Record::RelayStatus {
                state: r.u8()?,
                error: r.u8()?,
                url: r.rest_text()?,
            }
        }
        _ => Record::Other,
    })
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }
    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
    fn rest_text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(std::mem::take(&mut self.0)).ok()
    }
    fn addr(&mut self) -> Option<SocketAddr> {
        let ip = match self.u8()? {
            4 => IpAddr::V4(Ipv4Addr::from(self.array::<4>()?)),
            6 => IpAddr::V6(Ipv6Addr::from(self.array::<16>()?)),
            _ => return None,
        };
        Some(SocketAddr::new(ip, u16::from_be_bytes(self.array()?)))
    }
}

/// Adds an address as the endpoint reads it.
pub(crate) fn put_addr(out: &mut Vec<u8>, addr: SocketAddr) {
    match addr.ip().to_canonical() {
        IpAddr::V4(ip) => {
            out.push(4);
            out.extend(ip.octets());
        }
        IpAddr::V6(ip) => {
            out.push(6);
            out.extend(ip.octets());
        }
    }
    out.extend(addr.port().to_be_bytes());
}

/// The relays as the endpoint reads them, or `None` when one is too long.
pub(crate) fn relay_list(urls: &[String]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for url in urls {
        out.extend(u16::try_from(url.len()).ok()?.to_le_bytes());
        out.extend(url.as_bytes());
    }
    Some(out)
}

/// One setting of a new endpoint.
pub(crate) fn put_setting(out: &mut Vec<u8>, tag: u8, value: &[u8]) {
    out.push(tag);
    out.extend(u16::try_from(value.len()).unwrap_or(0).to_le_bytes());
    out.extend(value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend(
            u32::try_from(payload.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend(payload);
        out
    }

    #[test]
    fn records_are_read_one_after_another() {
        let mut udp = Vec::new();
        put_addr(&mut udp, SocketAddr::from((Ipv6Addr::LOCALHOST, 9)));
        put_addr(&mut udp, SocketAddr::from((Ipv4Addr::LOCALHOST, 7)));
        udp.extend(b"hi");
        let mut all = framed(5, &udp);
        all.extend(framed(6, &[0; 8]));
        all.extend(framed(13, &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 3, 0]));
        let read: Vec<_> = records(&all).collect();
        assert_eq!(
            read,
            [
                Some(Record::Udp {
                    to: SocketAddr::from((Ipv6Addr::LOCALHOST, 9)),
                    data: b"hi"
                }),
                Some(Record::Other),
                Some(Record::Reset {
                    conn: 1,
                    stream: 2,
                    code: 3
                }),
            ]
        );
    }

    #[test]
    fn a_record_cut_anywhere_is_told_and_ends_the_list() {
        let whole = framed(13, &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 3, 0]);
        for end in 1..whole.len() {
            let read: Vec<_> = records(&whole[..end]).collect();
            assert_eq!(read, [None], "cut at {end}");
        }
    }
}
