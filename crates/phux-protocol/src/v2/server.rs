//! What the server sends any client.

use super::ask::Verdict;
use super::event::Event;
use super::keys::{BlockRef, HostKey, InstanceId, LogId, OperationId, RunId, SessionKey, Stamp};
use super::message::messages;
use super::open::Kept;
use super::party::Attribution;
use super::status::Size;
use super::value::{Data, Opaque, Secret, Text, TypedToken, Written, open_byte};
use super::view::{Applied, CreatorList, FlavorList, HostView, Matches, Refusal, SessionView};
use crate::caps::CompressionSet;
use crate::ids::StreamId;
use crate::wire::frame::ErrorCode;

messages! {
    /// A message from the server to a client.
    pub enum ToClient {
        /// The greeting's answer.
        HelloOk = 0x80 "HELLO_OK" {
            /// Protocol major version. Same place as in 1.x.
            major: u16 = 1,
            /// Protocol minor version.
            minor: u16 = 2,
            /// Protocol patch version.
            patch: u16 = 3,
            /// This server process.
            server: InstanceId = 5,
            /// Most bytes in one `CUT_CHUNK`.
            max_chunk_bytes: u32 = 7,
            /// The compression in use, as a set of one. Absent: none.
            compression: Option<CompressionSet> = 9,
            /// Names this connection's typing, for `HELLO.typed_resume`.
            typed_stream: Option<TypedToken> = 10,
            /// How many typed `INPUT`s the resumed connection delivered.
            /// Absent: not known, and nothing may be typed again.
            typed_resumed: Option<u64> = 11,
            /// This host.
            host: HostKey = 12,
            /// This client's number. The server process never gives it to
            /// another. A connection that goes on with another's typing
            /// (`typed_resumed` is there) keeps that one's number, and with it
            /// its place in line for a size and its popups.
            client: u32 = 13,
            /// Who the server knows the caller to be. Absent: nobody it can
            /// confirm.
            you: Option<Box<Kept<Attribution>>> = 14,
            /// Names of optional things that are on: `for_reader`, `open_link`.
            features: Option<Vec<String>> = 15,
            /// The server program's version, to show.
            program: String = 16,
            /// What `HELLO.within` said. It is held to that.
            within: Option<Vec<String>> = 17,
            /// What this connection may do in one place at least, in the words
            /// of [`Verb`](super::Verb). It says what to offer and grants
            /// nothing. Absent: the server is older, and nothing is known.
            may: Option<Vec<String>> = 18,
            /// The same for what the owner has to say yes to each time. No
            /// word is in both.
            held: Option<Vec<String>> = 19,
        }
        /// Answers `PING`. Same bytes as 1.x.
        Pong = 0xFF "PONG" {
            /// What the `PING` said.
            nonce: u64 = 1,
        }
        /// A request, or without one the connection, failed. Fields 1 to 3
        /// keep their 1.x bytes forever.
        Failed = 0xC1 "ERROR" {
            /// The request.
            request_id: Option<u32> = 1,
            /// What kind of failure.
            code: ErrorCode = 2,
            /// What to tell a person.
            message: String = 3,
            /// What to tell a program.
            refusal: Option<Box<Refusal>> = 4,
            /// What that promises about what was asked. Always there for a
            /// request that has an operation. Absent, nothing is promised: do
            /// not ask again for what must not happen twice.
            outcome: Option<Failure> = 5,
            /// The operation that was asked for, when the request had one. It
            /// still says which request this was after a reconnect, when
            /// `request_id` no longer does.
            operation: Option<OperationId> = 6,
        }
        /// The server does not know a message that named no request. The
        /// connection goes on.
        NotKnown = 0xEC "UNSUPPORTED" {
            /// The message's type byte.
            byte: u8 = 4,
        }
        /// The server ends the connection. Same bytes as 1.x.
        Detached = 0x82 "DETACHED" {
            /// Why (`DetachReason`). One not known is no reason.
            reason: Option<u8> = 1,
            /// More about it.
            message: Option<String> = 2,
        }

        /// It was done, and there is nothing else to say.
        Done = 0xD5 "DONE" {
            /// The request.
            request_id: u32 = 1,
            /// The operation, when the request had one.
            operation: Option<OperationId> = 4,
        }
        /// What a change did.
        AppliedOk = 0xD6 "APPLIED" {
            /// The request.
            request_id: u32 = 1,
            /// What it did.
            applied: Box<Applied> = 4,
        }
        /// The host.
        HostViewed = 0xD7 "HOST_VIEW" {
            /// The request.
            request_id: u32 = 1,
            /// The host, or a part of it.
            view: Box<HostView> = 4,
            /// Whether another part follows.
            more: Option<bool> = 5,
        }
        /// A session.
        SessionViewed = 0xD8 "SESSION_VIEW" {
            /// The request.
            request_id: u32 = 1,
            /// The session, or a part of it.
            view: Written<SessionView> = 4,
            /// Whether another part follows.
            more: Option<bool> = 5,
        }
        /// What some words mean.
        Resolved = 0xD9 "RESOLVED" {
            /// The request.
            request_id: u32 = 1,
            /// Every block they could mean.
            matches: Box<Matches> = 4,
            /// Whether another part follows. More than one block in all of
            /// them, and nothing is guessed.
            more: Option<bool> = 5,
        }
        /// What a flavor name means. A guest hears only of what made a
        /// block they see, and of what they may open.
        Flavors = 0xDA "FLAVORS" {
            /// The request.
            request_id: u32 = 1,
            /// Every match.
            matches: Box<FlavorList> = 4,
            /// The options of each, in the same order.
            options: Vec<Opaque> = 5,
            /// Whether another part follows.
            more: Option<bool> = 6,
        }
        /// What can make blocks. A guest hears only of what made a
        /// block they see, and of what they may open.
        Creators = 0xDB "CREATORS" {
            /// The request.
            request_id: u32 = 1,
            /// They.
            list: Box<CreatorList> = 4,
            /// Whether another part follows.
            more: Option<bool> = 5,
        }
        /// Something changed. A gap in `view` or `live` means one was
        /// missed: read again.
        ///
        /// One change can take several of these, all with the same number: a
        /// block that moves between tabs changes both. Gather them until one
        /// comes without `more`, then apply them at once. What is between is
        /// no state the session was ever in. If the connection ends first,
        /// the number was never reached: drop them and read again.
        ///
        /// It names no server process. A connection never outlives the one in
        /// `HELLO_OK.server`, so every one of these is from that one.
        ///
        /// Each has exactly one of `view` and `live`, and `missed` has neither.
        /// A change to both kinds is sent as two, `view` first.
        EventSent = 0xDC "EVENT" {
            /// The host it happened on.
            host: HostKey = 4,
            /// The session it is about. Absent: the host's own lists.
            session: Option<SessionKey> = 5,
            /// The session's `view` after a stored change.
            view: Option<u64> = 6,
            /// The session's `live` after any other change, or the host's
            /// after any change to its lists.
            live: Option<u64> = 7,
            /// What changed.
            event: Box<Event> = 8,
            /// What a creator says about its own event.
            body: Option<Opaque> = 9,
            /// Whether another with the same number, for the same session,
            /// follows.
            more: Option<bool> = 10,
            /// The operation that did it, so a client knows its own block
            /// even when this comes before `APPLIED`. Absent: no request did.
            operation: Option<OperationId> = 11,
        }

        /// A view is open. Everything about it carries its stream number.
        ViewOpened = 0xDD "VIEW_OPENED" {
            /// The request.
            request_id: u32 = 1,
            /// Its number, never used again on this connection.
            stream: StreamId = 2,
            /// How the output comes.
            delivery: DeliveryKind = 4,
            /// The format it comes in at first. Each `CUT_BEGIN` names its
            /// own.
            format: String = 5,
            /// The run that is shown.
            run: RunId = 6,
            /// The formats `INPUT` may be in, by position. Empty: it can't
            /// be typed into from here.
            input: Vec<String> = 7,
            /// Which log it is, for `VIEW_OPEN.after_log`. A position in one
            /// means nothing in another.
            log: Option<LogId> = 8,
        }
        /// Something sent on a view was refused, and did nothing. The view
        /// goes on.
        ViewRefused = 0xED "VIEW_REFUSED" {
            /// The view.
            stream: StreamId = 2,
            /// The `INPUT` it is about, by its number. Absent: it is not
            /// about one.
            input: Option<u64> = 4,
            /// What to tell a program, such as who holds the input.
            refusal: Box<Refusal> = 5,
            /// What to tell a person.
            message: String = 6,
        }
        /// A picture begins: where a stream starts, or the newest of a
        /// snapshot, of which those between may be skipped. What was shown
        /// before stays until it is complete.
        CutBegin = 0xDE "CUT_BEGIN" {
            /// The view.
            stream: StreamId = 2,
            /// Its number, rising within the view.
            cut: u32 = 4,
            /// The output it includes: `OUTPUT` goes on after this. Of a
            /// snapshot, its number, rising within the run.
            after: u64 = 5,
            /// The size it is for.
            size: Option<Size> = 6,
            /// The format it, and the output after it, is in.
            format: Text = 7,
            /// Whether it leaves out older output that there still is, such as
            /// lines above a screen. The format says how to ask for them.
            /// Absent: nothing is left out.
            leaves_out: Option<bool> = 8,
        }
        /// Part of a picture.
        CutChunk = 0xDF "CUT_CHUNK" {
            /// The view.
            stream: StreamId = 2,
            /// The picture.
            cut: u32 = 4,
            /// Which part, from 0 with none missing.
            index: u32 = 5,
            /// The bytes.
            bytes: Data = 6,
        }
        /// A picture is complete. Show it.
        CutReady = 0xE0 "CUT_READY" {
            /// The view.
            stream: StreamId = 2,
            /// The picture.
            cut: u32 = 4,
        }
        /// Output of a stream.
        Output = 0xE1 "OUTPUT" {
            /// The view.
            stream: StreamId = 2,
            /// The picture it goes on from. Any other is out of date.
            cut: u32 = 4,
            /// Its number, one more than the last.
            seq: u64 = 5,
            /// The bytes.
            bytes: Data = 6,
        }
        /// One record of a log.
        LogRecord = 0xE2 "LOG_RECORD" {
            /// The view.
            stream: StreamId = 2,
            /// The run it belongs to. A new run counts from 1 again.
            run: RunId = 4,
            /// Its number.
            seq: u64 = 5,
            /// When.
            at: Stamp = 6,
            /// What kind of record, in the creator's words.
            kind: Text = 7,
            /// Whether the creator kept something back.
            withheld: Option<bool> = 8,
            /// The creator's own number for it.
            source_seq: Option<u64> = 9,
            /// Who wrote it, when that is not the block itself. Never set on
            /// what an agent streams.
            by: Option<Box<Kept<Attribution>>> = 10,
            /// The record.
            body: Data = 11,
        }
        /// Records of a log that are no longer held.
        LogGap = 0xE3 "LOG_GAP" {
            /// The view.
            stream: StreamId = 2,
            /// The run they belong to.
            run: RunId = 4,
            /// The first one missing.
            from: u64 = 5,
            /// The last one missing.
            to: u64 = 6,
        }
        /// Bytes from whoever serves the view, in the terms of its format.
        ViewDown = 0xE5 "VIEW_DOWN" {
            /// The view.
            stream: StreamId = 2,
            /// The bytes.
            bytes: Data = 4,
        }
        /// A view is over. Its number is never used again.
        ViewEnd = 0xE6 "VIEW_END" {
            /// The view.
            stream: StreamId = 2,
            /// Why.
            why: EndWhy = 4,
            /// The last output sent.
            last: Option<u64> = 5,
            /// More about it.
            message: Option<String> = 6,
        }

        /// What a method returned.
        BlockResult = 0xE7 "BLOCK_RESULT" {
            /// The request.
            request_id: u32 = 1,
            /// The result.
            result: Opaque = 4,
            /// The operation, when the request had one.
            operation: Option<OperationId> = 5,
        }
        /// What became of an answer.
        Answered = 0xE8 "ANSWERED" {
            /// The request.
            request_id: u32 = 1,
            /// What.
            verdict: Verdict = 4,
            /// Why, when it was refused.
            why: Option<String> = 5,
            /// The operation, when the request had one.
            operation: Option<OperationId> = 6,
        }
        /// A caller is attached.
        CallerAttached = 0xE9 "CALLER_ATTACHED" {
            /// The request.
            request_id: u32 = 1,
            /// Its number on this connection.
            caller: u32 = 3,
            /// Who it is.
            you: Box<Kept<Attribution>> = 4,
        }
        /// An agent has a block and an identity.
        AgentRegistered = 0xEA "AGENT_REGISTERED" {
            /// The request.
            request_id: u32 = 1,
            /// Its number on this connection, to which it is now attached.
            caller: u32 = 3,
            /// Its block.
            block: BlockRef = 4,
            /// Its secret. The server keeps only a hash.
            token: Secret = 5,
        }
        /// One value kept for a plugin.
        DataValue = 0xEB "DATA" {
            /// The request.
            request_id: u32 = 1,
            /// Its key. Absent: there is none.
            key: Option<String> = 4,
            /// The value.
            value: Option<Data> = 5,
            /// Its revision.
            revision: Option<u64> = 6,
            /// Whether another follows.
            more: Option<bool> = 7,
        }
    }
}

open_byte! {
    /// What a failed request promises.
    pub enum Failure {
        /// It was not tried. Nothing happened.
        Refused = 1,
        /// It was tried and did not work.
        Failed = 2,
        /// Nobody knows whether it happened.
        Unknown = 3,
        /// Nothing the viewer can draw is something the creator can send.
        NoFormat = 4,
    }
}

open_byte! {
    /// How a view's output comes.
    pub enum DeliveryKind {
        /// A starting picture, then every byte.
        Stream = 1,
        /// Numbered records.
        Log = 2,
        /// Only the newest value.
        Snapshot = 3,
    }
}

open_byte! {
    /// Why a view is over.
    pub enum EndWhy {
        /// The client closed it.
        Asked = 1,
        /// The block's run ended.
        RunEnded = 2,
        /// The block is gone.
        BlockGone = 3,
        /// Its creator went down.
        CreatorAway = 4,
        /// The host it is on can't be reached.
        HostUnreachable = 5,
        /// The client may no longer watch it.
        NotAllowed = 6,
    }
}
