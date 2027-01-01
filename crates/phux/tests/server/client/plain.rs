//! Frames that no client of this version would send.

use std::io::{Read as _, Write as _};

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::framing::split_frame;

use super::Client;

const LAST: u64 = 0x7068_7578;

impl Client {
    /// Send this as it is. Whether the server still answers, and has not hung up.
    pub fn sends(&mut self, frame: &[u8]) -> bool {
        let mut out = BytesMut::from(frame);
        let ping = FromClient::from(ask::Ping { nonce: LAST });
        ping.encode(&mut out).unwrap();
        if self.stream.write_all(&out).is_err() {
            return false;
        }
        while let Some(frame) = self.comes() {
            let said = wire::FromServer::decode(&frame).unwrap();
            if matches!(said, wire::FromServer::Client(ToClient::Pong(back)) if back.nonce == LAST)
            {
                return true;
            }
        }
        false
    }

    /// Have the program of a view draw it again.
    pub fn look_again(&mut self, stream: StreamId) {
        let bytes = wire::Data(Bytes::from_static(b"again"));
        self.send(ask::ViewUp { stream, bytes });
    }

    /// The next frame. None once the server has hung up.
    fn comes(&mut self) -> Option<Bytes> {
        loop {
            if let Some(frame) = split_frame(&mut self.bytes).unwrap() {
                return Some(frame.freeze());
            }
            let mut some = [0; 16 * 1024];
            match self.stream.read(&mut some) {
                Ok(0) => return None,
                Ok(n) => self.bytes.extend_from_slice(&some[..n]),
                Err(why) if why.kind() == std::io::ErrorKind::ConnectionReset => return None,
                Err(why) => panic!("no answer: {why}"),
            }
        }
    }
}
