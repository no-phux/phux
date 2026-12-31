//! What a person or a program does to a block: input, its size, who has the
//! keyboard, and signals.

use std::cell::Cell;
use std::io::Write as _;

use bytes::Bytes;
use phux_client_core::blocks::Ask;
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{
    SIGNAL_ARGS, Signal, SignalArgs, act_of, colors_bytes, event_bytes,
};

use super::{Client, cells, rand_bytes, same};

impl Client {
    /// Bytes that a client of this version may never send.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// Hear until a view shows this.
    pub fn shows(&mut self, stream: StreamId, text: &str) {
        // Only what is new since the last look: a large picture comes in many messages, and to
        // read all of it after each takes longer than the server does.
        let looked = Cell::new((0, 0));
        self.until(text, |client| {
            let view = &client.views[&stream];
            let (cuts, len) = looked.replace((view.cuts, view.bytes.len()));
            let is_same = cuts == view.cuts;
            let from = if is_same {
                len.saturating_sub(text.len())
            } else {
                0
            };
            String::from_utf8_lossy(&view.bytes[from..]).contains(text)
        });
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
        let form = self.views[&stream].events;
        self.put_in(stream, act_of(event), form, event_bytes(event));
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
        self.send(ask::Resize {
            stream,
            size,
            scale: None,
        });
    }
}

impl Client {
    /// Say yes or no to what a block asks, once it does. Gives the question.
    pub fn confirms(&mut self, block: BlockKey, yes: bool) -> Ask {
        self.replies(block, &wire::Reply::Confirm(yes))
    }

    /// Give this answer to what a block asks, once it does. Gives the question.
    pub fn replies(&mut self, block: BlockKey, reply: &wire::Reply) -> Ask {
        let asked = |client: &Self| {
            let live = client.mirror.view().unwrap().live_of(block);
            live.and_then(|live| live.asks.first().cloned())
        };
        self.until("it asks", |client| asked(client).is_some());
        let ask = asked(self).unwrap();
        let block = wire::BlockRef {
            host: same(&self.host),
            block: same(&block),
        };
        let answered = self.ask(|request_id| {
            let answer = AskAnswer {
                request_id,
                caller: None,
                block,
                ask: same(&ask.id),
                revision: ask.revision,
                operation: same(&OperationId::from_bytes(rand_bytes())),
                reply: Box::new(wire::Private(wire::Open::Known(reply.clone()))),
                asked_by: None,
            };
            answer.into()
        });
        let Ok(ToClient::Answered(answered)) = answered else {
            panic!("that is no answer: {answered:?}");
        };
        assert_eq!(answered.verdict, wire::Verdict::Taken);
        self.until("it asks no more", |client| asked(client).is_none());
        ask
    }
}
