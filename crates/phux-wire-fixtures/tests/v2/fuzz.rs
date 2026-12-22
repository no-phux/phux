//! Frames damaged at random, with the seed that made them.
//!
//! `PHUX_DECODE_FUZZ_ITERS` raises the number for a longer run (about 20,000
//! a second for each thread in a release build), and `PHUX_DECODE_FUZZ_SEED`
//! picks another walk.

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::relay::{Numbers, Passing};
use phux_protocol::v2::{compress, offered_version};
use phux_protocol::wire::decode::Decoder;
use phux_wire_fixtures::v2::{Sample, messages};

use crate::support::{build, fields};

/// xorshift64*: tiny and reproducible.
struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() >> 33).unwrap() % n.max(1)
    }

    fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }
}

/// Whether every field can be taken apart again.
fn is_framed(frame: &Bytes) -> bool {
    let length = u32::try_from(frame.len() - 4).unwrap().to_be_bytes();
    let mut dec = Decoder::new(&frame[5..]);
    let whole = std::iter::from_fn(|| dec.read_field().transpose()).all(|field| field.is_ok());
    whole && frame[..4] == length
}

fn env(name: &str, default: u64) -> u64 {
    let set = std::env::var(name).ok();
    set.and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// One change to a frame. The framing stays right most of the time, or
/// nothing past it would ever be reached.
fn damage(rng: &mut Rng, frame: &Bytes, others: &[Vec<(u32, Vec<u8>)>]) -> Bytes {
    let mut all = fields(frame);
    let byte = if rng.below(40) == 0 {
        rng.byte()
    } else {
        frame[4]
    };
    let pick = |rng: &mut Rng, n: usize| rng.below(n);
    if all.is_empty() {
        return build(byte, &[(1, vec![rng.byte(); 4])]);
    }
    let at = pick(rng, all.len());
    match rng.below(9) {
        0 => drop(all.remove(at)),
        1 => all.push(all[at].clone()),
        2 => all[at].0 = u32::try_from(rng.below(24)).unwrap(),
        3 => {
            let other = &others[pick(rng, others.len())];
            if !other.is_empty() {
                all[at].1.clone_from(&other[pick(rng, other.len())].1);
            }
        }
        4 => {
            let end = pick(rng, all[at].1.len() + 1);
            all[at].1.truncate(end);
        }
        5 => {
            let byte = rng.byte();
            let end = pick(rng, all[at].1.len() + 1);
            all[at].1.insert(end, byte);
        }
        6 | 7 => {
            for _ in 0..=rng.below(4) {
                let end = pick(rng, all[at].1.len());
                if let Some(byte) = all[at].1.get_mut(end) {
                    *byte = [rng.byte(), b'"', b'{', b'0'][rng.below(4)];
                }
            }
        }
        _ => {
            let mut raw = build(byte, &all).to_vec();
            let end = pick(rng, raw.len());
            raw[end] = rng.byte();
            return raw.into();
        }
    }
    build(byte, &all)
}

/// Whatever is read says the same again, and goes on only as something the
/// next host can read.
fn check(message: &Sample, frame: &Bytes) -> bool {
    let _ = offered_version(frame);
    let _ = compress(frame);
    let is_up = matches!(message, Sample::Up(_));
    let pass = |frame: &Bytes| {
        if is_up {
            Passing::from_client(frame)
        } else {
            Passing::from_server(frame)
        }
    };
    if let Ok(passing) = pass(frame) {
        let has = passing.numbers();
        let to = Numbers {
            request_id: has.request_id.map(|_| 9),
            stream: has.stream.and(StreamId::new(9)),
        };
        let mut out = BytesMut::new();
        passing.pass(to, None, &mut out).unwrap();
        let there = pass(&out.freeze()).expect("the next host can read it");
        assert_eq!(there.numbers(), to);
    }
    let read = match message.try_read_like(frame) {
        Ok(read) => read,
        Err(error) => {
            // There is an answer only where there is a connection to give it.
            assert!(!error.ends_connection() || error.answer().is_none());
            return false;
        }
    };
    assert_eq!(read.read_like(&read.frame()), read);
    true
}

#[test]
fn damaged_frames_are_read_the_same_twice_or_refused() {
    let seed = env("PHUX_DECODE_FUZZ_SEED", 0x9E37_79B9_7F4A_7C15);
    let iters = env("PHUX_DECODE_FUZZ_ITERS", 300) * 64;
    let mut rng = Rng(seed | 1);
    let samples = messages();
    let frames: Vec<_> = samples.iter().map(Sample::frame).collect();
    let others: Vec<_> = frames.iter().map(|frame| fields(frame)).collect();
    let mut read = 0;
    for n in 0..iters {
        let at = rng.below(samples.len());
        let mut frame = damage(&mut rng, &frames[at], &others);
        if rng.below(3) == 0 && frame.len() > 5 && is_framed(&frame) {
            frame = damage(&mut rng, &frame, &others);
        }
        let checked = std::panic::catch_unwind(|| check(&samples[at], &frame));
        let checked = checked.unwrap_or_else(|_| {
            panic!(
                "seed {seed}, frame {n} of {}: {frame:02x?}",
                samples[at].name()
            )
        });
        read += u64::from(checked);
    }
    // Damage that is always refused would prove nothing.
    assert!(read > iters / 20, "{read} of {iters} were read");
}
