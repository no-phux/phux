//! Frames taken apart and put together by hand.

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::{FromClient, FromCreator, MessageSpec, ToClient, ToCreator};
use phux_protocol::wire::decode::Decoder;
use phux_protocol::wire::encode::Encoder;

pub const SETS: [(&str, &[MessageSpec]); 4] = [
    ("client", FromClient::SPECS),
    ("creator", FromCreator::SPECS),
    ("server, to a client", ToClient::SPECS),
    ("server, to a creator", ToCreator::SPECS),
];

pub fn spec(name: &str, sender: &str) -> MessageSpec {
    let mut specs = SETS.iter().filter(|(from, _)| *from == sender);
    let specs = specs.next().unwrap().1;
    *specs.iter().find(|spec| spec.name == name).unwrap()
}

/// The fields of a frame, in order.
pub fn fields(frame: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let mut dec = Decoder::new(&frame[5..]);
    let mut out = Vec::new();
    while let Some((id, value)) = dec.read_field().unwrap() {
        out.push((id, value.to_vec()));
    }
    out
}

/// A frame of these fields.
pub fn build(byte: u8, fields: &[(u32, Vec<u8>)]) -> Bytes {
    let mut body = BytesMut::from(&[byte][..]);
    for (id, value) in fields {
        Encoder::new(&mut body).write_field(*id, value);
    }
    let mut frame = BytesMut::new();
    frame.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(&body);
    frame.freeze()
}
