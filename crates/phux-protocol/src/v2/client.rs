//! What any client sends.

use super::ask::Reply;
use super::event::{DataAt, Looked, Subscription};
use super::keys::{BlockKey, BlockRef, HostKey, LogId, OperationId, RunId, SessionKey, TabKey};
use super::message::messages;
use super::names::{AskId, CreatorName, ExternalId};
use super::open::Open;
use super::request::Op;
use super::status::Size;
use super::value::{Data, Opaque, Private, Secret, TypedToken};
use crate::caps::CompressionSet;
use crate::ids::StreamId;

mod choices;

use choices::AskedBy;
pub use choices::{Act, Hold, Target};

messages! {
    /// A message from a client to the server.
    ///
    /// `caller` says which attached caller speaks. Without it, a connection for
    /// one caller means that one, and any other nobody. `asked_by` is taken
    /// only from a linked host, and says for whom. It never grants anything.
    pub enum FromClient {
        /// The first message. Fields 1 to 5 keep their 1.x bytes forever:
        /// a 1.x server then says why it refuses.
        Hello = 0x01 "HELLO" => "HELLO_OK" {
            /// What the client calls itself.
            client_name: String = 1,
            /// Protocol major version. Another one is refused.
            major: u16 = 2,
            /// Protocol minor version.
            minor: u16 = 3,
            /// Protocol patch version.
            patch: u16 = 4,
            /// Fixed bytes a 1.x server needs to read on. Ignored in 2.0.
            legacy: Data = 5,
            /// Compressions it accepts, as in 1.x.
            compression: Option<CompressionSet> = 6,
            /// The connection `phux stdio-bridge` came over, as in 1.x.
            ssh_origin: Option<Data> = 9,
            /// Whether it can take each view on a QUIC stream of its own.
            quic_streams: Option<bool> = 10,
            /// The device it runs on, as in 1.x.
            platform: Option<String> = 12,
            /// The dropped connection whose typing it continues, as in 1.x.
            typed_resume: Option<TypedToken> = 16,
            /// Whether the connection speaks for several callers. A request
            /// that names none then has none.
            shared: Option<bool> = 17,
            /// Optional things it can do, and kinds of change it knows that are
            /// not in 2.0.0.
            features: Option<Vec<String>> = 18,
            /// Most bytes it takes in one `CUT_CHUNK`.
            max_chunk_bytes: Option<u32> = 19,
            /// Whether it only looks: what changes anything is then refused.
            only_looks: Option<bool> = 20,
        }
        /// Asks for a computer that this server has linked. Only before
        /// `HELLO`: what follows `DONE` is for that computer, `HELLO` first.
        To = 0x74 "TO" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// Its name here, never an address.
            computer: String = 4,
        }
        /// Asks for a `PONG`. Allowed before `HELLO`. Same bytes as 1.x.
        Ping = 0x7F "PING" => "PONG" {
            /// What the `PONG` repeats.
            nonce: u64 = 1,
        }
        /// Leaves. Same bytes as 1.x.
        Detach = 0x03 "DETACH" => "DETACHED" {}

        /// Changes blocks, tabs or sessions. Asking again with the same
        /// operation id gives the first answer.
        Apply = 0x57 "APPLY" => "APPLIED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// Names the request.
            operation: OperationId = 4,
            /// The change.
            op: Box<Op> = 5,
            /// Options for each new block in it, in order, or the new ones to
            /// run a block again with. The request holds only the SHA-256 of
            /// each one's bytes, exactly as they are here.
            options: Option<Vec<Opaque>> = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Asks what an earlier request did.
        ReceiptRead = 0x58 "RECEIPT_READ" => "APPLIED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The request.
            operation: OperationId = 4,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Reads the host.
        HostRead = 0x59 "HOST_READ" => "HOST_VIEW" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Reads one session, whole.
        SessionRead = 0x5A "SESSION_READ" => "SESSION_VIEW" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The session.
            session: SessionKey = 4,
            /// The linked host it is on. Absent: this one.
            host: Option<HostKey> = 5,
            /// The name of the one to read when there is no such session, for
            /// who has no list yet and sends a key of zeros. Empty: the one
            /// that this person was shown last, else one that somebody shows,
            /// or the first with anything in it. An older server refuses this
            /// as it does any session it lacks.
            name: Option<String> = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Asks which blocks some words mean: `self`, `right`, `starter`,
        /// `@7`, `^3fga2c`, `%tests`, `studio/%tests`.
        Resolve = 0x5B "RESOLVE" => "RESOLVED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// Which attached caller `self` is.
            caller: Option<u32> = 3,
            /// The words.
            words: String = 4,
            /// The block that `right` and the like start from. Absent: the
            /// caller's own.
            of: Option<BlockRef> = 5,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Asks what a flavor name means on the host that will run it.
        FlavorsRead = 0x5C "FLAVORS_READ" => "FLAVORS" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The name, or `plugin/name`. Absent: every flavor.
            name: Option<String> = 4,
            /// Only this creator's.
            creator: Option<CreatorName> = 5,
            /// The linked host that will run it. Absent: this one.
            host: Option<HostKey> = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Reads what can make blocks.
        CreatorsRead = 0x5D "CREATORS_READ" => "CREATORS" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Says what to send `EVENT`s about.
        Subscribe = 0x5E "SUBSCRIBE" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// Everything wanted.
            to: Box<Subscription> = 4,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }

        /// Watches one output of a block. With `quic_streams` it may be the
        /// first message on a new QUIC stream, which then carries this view
        /// and nothing else.
        ViewOpen = 0x5F "VIEW_OPEN" => "VIEW_OPENED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The block.
            block: BlockRef = 4,
            /// The output's declared name.
            output: String = 5,
            /// The formats this client can draw, best first. When the block
            /// has none of them, only this view is refused.
            formats: Vec<String> = 6,
            /// How large it is drawn here.
            size: Option<Size> = 7,
            /// For a log: which one it has records of. When the block has
            /// another now, the view starts at the first record held.
            after_log: Option<LogId> = 11,
            /// For a log: the run of the last record it has.
            after_run: Option<RunId> = 8,
            /// For a log: the number of the last record it has.
            after: Option<u64> = 9,
            /// Whether it only looks. It then never owns the size and can't
            /// type.
            only_looks: Option<bool> = 10,
            /// Its first `VIEW_UP`. What ended has no other.
            up: Option<Data> = 12,
            /// For a snapshot: it answers pictures with `VIEW_SHOWN`, so few
            /// are on their way. Absent, what is written counts.
            answers: Option<bool> = 13,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Says that this client is done with a picture of a snapshot: it is
        /// on the screen, or can't be drawn.
        ///
        /// While nobody can see the view it says nothing, and soon gets
        /// nothing. The last picture of a run that ended comes all the same.
        ViewShown = 0x73 "VIEW_SHOWN" {
            /// The view.
            stream: StreamId = 2,
            /// This picture and those before it.
            cut: u32 = 4,
        }
        /// Stops watching.
        ViewClose = 0x60 "VIEW_CLOSE" => "VIEW_END" {
            /// The view.
            stream: StreamId = 2,
        }
        /// Typing, or anything else a person or program puts into a block.
        Input = 0x61 "INPUT" {
            /// The view.
            stream: StreamId = 2,
            /// Rises by one with each `INPUT` on the connection. What refuses
            /// one names it.
            seq: u64 = 4,
            /// What kind of input it is.
            act: Act = 5,
            /// The position of its format in `VIEW_OPENED.input`.
            format: u16 = 6,
            /// The input.
            bytes: Data = 7,
        }
        /// Says how large the block is drawn here now. Applied when this
        /// client owns the size, and kept for when it does.
        Resize = 0x62 "RESIZE" {
            /// The view.
            stream: StreamId = 2,
            /// The size.
            size: Size = 4,
        }
        /// Bytes for whoever serves the view, in the terms of its format:
        /// an acknowledgement, a request for older lines.
        ViewUp = 0x63 "VIEW_UP" {
            /// The view.
            stream: StreamId = 2,
            /// The bytes.
            bytes: Data = 4,
        }
        /// Puts input into a block, and says what became of it.
        SendInput = 0x64 "SEND_INPUT" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// Names the request. Sending it again types nothing twice.
            operation: OperationId = 4,
            /// The block.
            block: BlockRef = 5,
            /// What kind of input it is.
            act: Act = 6,
            /// The input.
            input: Opaque = 7,
            /// Only if nobody typed there for this long.
            quiet_ms: Option<u32> = 8,
            /// Only while the program of this name reads there. Else `no_reader`.
            for_reader: Option<String> = 9,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Changes who sizes a block.
        SizeClaim = 0x65 "SIZE_CLAIM" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The block.
            block: BlockRef = 4,
            /// What to do.
            claim: Hold = 5,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Asks to be the only one who may type into a block, or stops
        /// being.
        LeaseClaim = 0x66 "LEASE_CLAIM" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The block.
            block: BlockRef = 4,
            /// What to do. Pinning does not apply.
            claim: Hold = 5,
            /// For how long.
            for_ms: Option<u32> = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Says what this client shows, so others can read it. What is left
        /// out is not known.
        Showing = 0x67 "SHOWING" {
            /// The session.
            session: Option<SessionKey> = 4,
            /// The tab.
            tab: Option<TabKey> = 5,
            /// The block that has the keyboard.
            block: Option<BlockKey> = 6,
            /// Whether that block fills the screen.
            zoomed: Option<bool> = 7,
            /// Every block drawn on the screen now. What is unseen in them
            /// is seen, and stays so while they are here. Empty when nothing
            /// is: the screen is off, or shows something else. Absent, it is
            /// not known, and counts as nothing.
            visible: Option<Vec<BlockKey>> = 8,
        }
        /// Says what a person has looked at elsewhere, such as in a
        /// notification.
        Seen = 0x71 "SEEN" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// What, and how far. A later time than the server's counts
            /// as now.
            looked: Box<Looked> = 4,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Makes other clients leave, and never the one that asks: those that
        /// show the session, or any at all.
        DetachClients = 0x72 "DETACH_CLIENTS" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The session. Absent: every one of the host.
            session: Option<SessionKey> = 4,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Asks a client to show a block.
        Show = 0x68 "SHOW" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The client's number.
            client: u32 = 4,
            /// The block.
            block: BlockRef = 5,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }

        /// Runs a method that only reads. A method declared to do more is
        /// refused, and named.
        BlockRead = 0x69 "BLOCK_READ" => "BLOCK_RESULT" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// What is asked.
            to: Box<Target> = 4,
            /// The method's name.
            method: String = 5,
            /// Its arguments.
            args: Opaque = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Runs a method that may change something. It is checked, approved
        /// and logged by the method's name before its arguments go anywhere.
        BlockCall = 0x6A "BLOCK_CALL" => "BLOCK_RESULT" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// What is asked.
            to: Box<Target> = 4,
            /// The method's name.
            method: String = 5,
            /// Its arguments.
            args: Opaque = 6,
            /// Names the request.
            operation: OperationId = 8,
            /// Whether a dangerous one is really meant.
            confirm: Option<bool> = 9,
            /// How long the caller waits.
            within_ms: Option<u32> = 10,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Answers a block's question.
        AskAnswer = 0x6B "ASK_ANSWER" => "ANSWERED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// The block that asks.
            block: BlockRef = 4,
            /// The question.
            ask: AskId = 5,
            /// The revision of it that was answered.
            revision: u64 = 6,
            /// Names the answer.
            operation: OperationId = 7,
            /// The answer.
            reply: Box<Private<Open<Reply>>> = 8,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }

        /// Attaches an identity the server issued to this connection.
        CallerAttach = 0x6C "CALLER_ATTACH" => "CALLER_ATTACHED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The identity's secret.
            token: Secret = 4,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Takes an identity off this connection. The identity stays good.
        CallerDetach = 0x6D "CALLER_DETACH" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The caller.
            caller: u32 = 3,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Gives an agent a block and an identity, one per conversation.
        AgentRegister = 0x6E "AGENT_REGISTER" => "AGENT_REGISTERED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The agent program's own id for the conversation.
            conversation: ExternalId = 4,
            /// The agent program, such as `claude`.
            agent: String = 5,
            /// What to call it.
            name: Option<String> = 6,
            /// The session it goes in. Absent: that of the block it runs in,
            /// else the host's intake.
            session: Option<SessionKey> = 7,
            /// The block it can be seen running in.
            runs_in: Option<BlockRef> = 8,
            /// The block it ends with.
            bound_to: Option<BlockKey> = 9,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }

        /// Reads values kept for plugins.
        DataRead = 0x6F "DATA_READ" => "DATA" {
            /// Echoed in each answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// What they belong to.
            at: Box<DataAt> = 4,
            /// The key, or the start of several.
            key: String = 5,
            /// Whether `key` is only the start.
            prefix: Option<bool> = 6,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
        /// Keeps a value for a plugin, or removes it. No key means anything
        /// to the server.
        DataWrite = 0x70 "DATA_WRITE" => "DONE" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The attached caller.
            caller: Option<u32> = 3,
            /// What it belongs to.
            at: Box<DataAt> = 4,
            /// The key.
            key: String = 5,
            /// The value. Absent: remove it.
            value: Option<Data> = 6,
            /// Only if this is its revision now; 0 is none.
            expected: Option<u64> = 7,
            /// Who asked another host for it.
            asked_by: AskedBy = 15,
        }
    }
}
