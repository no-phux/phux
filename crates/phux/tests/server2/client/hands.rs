//! What a person or a program does to a block: input, its size, who has the
//! keyboard, and signals.

use std::io::Read as _;
use std::time::{Duration, Instant};

use bytes::Bytes;
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{
    SIGNAL_ARGS, Signal, SignalArgs, act_of, colors_bytes, event_bytes,
};

use super::{Client, cells, same};
use crate::server::SOON;

impl Client {
    /// Ask for nothing so long. What comes is kept for the next `hear`.
    pub fn rests(&mut self, lasts: Duration) {
        let end = Instant::now() + lasts;
        let mut some = [0; 16 * 1024];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            self.stream.set_read_timeout(Some(left)).unwrap();
            let Ok(n) = self.stream.read(&mut some) else {
                break;
            };
            assert_ne!(n, 0, "the server hung up");
            self.read += n;
            self.bytes.extend_from_slice(&some[..n]);
        }
        self.stream.set_read_timeout(Some(SOON)).unwrap();
    }

    pub fn type_in(&mut self, stream: StreamId, text: &str) {
        assert!(self.still_types(stream, text), "the server is there");
    }

    /// Whether the server still takes it.
    pub fn still_types(&mut self, stream: StreamId, text: &str) -> bool {
        let bytes = Bytes::copy_from_slice(text.as_bytes());
        let input = self.input(stream, wire::Act::Typed, 0, bytes);
        self.still_sends(input)
    }

    /// A key, a paste or the pointer, for the terminal to write as its
    /// program wants it.
    pub fn event_in(&mut self, stream: StreamId, event: &InputEvent) {
        self.put_in(stream, act_of(event), 1, event_bytes(event));
    }

    /// What it draws text in, and what is behind that: a gray each.
    pub fn colors_in(&mut self, stream: StreamId, text: u8, behind: u8) {
        let gray = |n| TerminalColor { r: n, g: n, b: n };
        let colors = colors_bytes(TerminalDefaultColors {
            foreground: gray(text),
            background: gray(behind),
        });
        self.put_in(stream, wire::Act::Focus, 3, colors);
    }

    fn put_in(&mut self, stream: StreamId, act: wire::Act, format: u16, bytes: Bytes) {
        let input = self.input(stream, act, format, bytes);
        self.send(input);
    }

    const fn input(
        &mut self,
        stream: StreamId,
        act: wire::Act,
        format: u16,
        bytes: Bytes,
    ) -> ask::Input {
        self.typed += 1;
        ask::Input {
            stream,
            seq: self.typed,
            act,
            format,
            bytes: wire::Data(bytes),
        }
    }

    /// Say what it wants with a block's size.
    pub fn claim(
        &mut self,
        block: BlockKey,
        claim: ask::Hold,
    ) -> Result<ToClient, wire::server::Failed> {
        let block = wire::BlockRef {
            host: same(&self.host),
            block: same(&block),
        };
        self.ask(|request_id| {
            let claim = ask::SizeClaim {
                request_id,
                caller: None,
                block,
                claim,
                asked_by: None,
            };
            claim.into()
        })
    }

    /// Ask to be the only one who types into a block, or give that up.
    pub fn lease(
        &mut self,
        block: BlockKey,
        claim: ask::Hold,
        for_ms: Option<u32>,
    ) -> Result<ToClient, wire::server::Failed> {
        let block = wire::BlockRef {
            host: same(&self.host),
            block: same(&block),
        };
        self.ask(|request_id| {
            let claim = ask::LeaseClaim {
                request_id,
                caller: None,
                block,
                claim,
                for_ms,
                asked_by: None,
            };
            claim.into()
        })
    }

    /// Use one of the methods of a terminal that send signals.
    pub fn signal(
        &mut self,
        block: BlockKey,
        method: &str,
        signal: Signal,
        operation: OperationId,
        confirm: bool,
    ) -> Result<ToClient, wire::server::Failed> {
        let block = wire::BlockRef {
            host: same(&self.host),
            block: same(&block),
        };
        let args = serde_json::to_vec(&SignalArgs { signal }).unwrap();
        let args = wire::Opaque::new(SIGNAL_ARGS, args);
        self.call(ask::Target::Block(block), method, args, operation, confirm)
    }

    /// Use a method that may change something.
    pub fn call(
        &mut self,
        to: ask::Target,
        method: &str,
        args: wire::Opaque,
        operation: OperationId,
        confirm: bool,
    ) -> Result<ToClient, wire::server::Failed> {
        self.ask(|request_id| {
            let call = ask::BlockCall {
                request_id,
                caller: None,
                to: Box::new(to),
                method: method.to_owned(),
                args,
                operation: same(&operation),
                confirm: confirm.then_some(true),
                within_ms: None,
                asked_by: None,
            };
            call.into()
        })
    }

    pub fn resize(&mut self, stream: StreamId, width: u32, height: u32) {
        let size = cells((width, height));
        self.send(ask::Resize { stream, size });
    }
}
