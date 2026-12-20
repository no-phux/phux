//! The arguments of the coordination MCP tools, declared once. Each
//! struct's JSON Schema is that tool's published input schema, and the
//! tool deserializes its arguments into it.

use schemars::JsonSchema;
use serde::Deserialize;

use super::MAX_CLAIM_SECS;

/// What an `as` argument names.
const ADDRESS: &str = "Speak as this address instead of this pane. An address is a pane \
    (`@749`), a labelled pane (`pi@749`), or a bare name for something outside a pane. On a host \
    joined to a hub, `hub/@749` is the hub's pane; on a hub, `min-api/@3` is a satellite's.";

/// What a `conversation_record` argument does.
const CONVERSATION_RECORD: &str = "Exact private conversation.json from phux chat invite/join. \
    Pins this call's hub and identity independently of the MCP host's HOME/profile; defaults the \
    sender/reader to that conversation's inbox. Does not redirect claims.";

/// `phux_mail_send`: one message to one or more agents.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MailSendRequest {
    /// Recipients, each an address as `as` takes.
    #[schemars(length(min = 1, max = 32), inner(length(min = 1, max = 128)))]
    pub to: Vec<String>,
    /// Thread slug: the branch, PR or task the message is about.
    #[schemars(length(min = 1, max = 64), pattern(r"^[A-Za-z0-9._-]+$"))]
    pub thread: String,
    /// The message text.
    #[schemars(length(min = 1, max = 65536))]
    pub message: String,
    /// Durable mail operation identity in this work store; reuse only with identical semantic
    /// arguments. If omitted, generated once and returned on success or uncertain failure. Not
    /// the MCP adapter `idempotency_key`.
    #[schemars(
        length(min = 32, max = 32),
        pattern(r"^[0-9a-fA-F]{32}$"),
        extend("not" = { "const": "00000000000000000000000000000000" })
    )]
    pub operation_id: Option<String>,
    /// Who to speak as.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
    /// The conversation to send in.
    #[schemars(length(min = 2, max = 4096), pattern("^/"), description = CONVERSATION_RECORD)]
    pub conversation_record: Option<String>,
}

/// `phux_mail_read`: the caller's mail.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MailReadRequest {
    /// Thread slug: the branch, PR or task the message is about.
    #[schemars(length(min = 1, max = 64), pattern(r"^[A-Za-z0-9._-]+$"))]
    pub thread: Option<String>,
    /// Include messages already read.
    #[serde(default)]
    pub all: bool,
    /// Leave the messages unread.
    #[serde(default)]
    pub peek: bool,
    /// Who to read as.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
    /// The conversation to read.
    #[schemars(length(min = 2, max = 4096), pattern("^/"), description = CONVERSATION_RECORD)]
    pub conversation_record: Option<String>,
}

/// `phux_mail_ack`: mark one message handled.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MailAckRequest {
    /// Message id from `phux_mail_read`.
    #[schemars(length(min = 32, max = 32), pattern(r"^[0-9a-f]{32}$"))]
    pub id: String,
    /// Who to acknowledge as.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
    /// The conversation the message is in.
    #[schemars(length(min = 2, max = 4096), pattern("^/"), description = CONVERSATION_RECORD)]
    pub conversation_record: Option<String>,
}

/// `phux_claim_take`: one acquisition of absolute paths.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimTakeRequest {
    /// Absolute paths to claim.
    #[schemars(inner(length(min = 2, max = 4096), pattern("^/")))]
    pub paths: Vec<String>,
    /// Take a shared claim, which coexists with other shared claims. Default exclusive.
    #[serde(default)]
    pub shared: bool,
    /// Lapse after this many seconds. Default 3600, at most 86400.
    #[schemars(range(min = 1, max = MAX_CLAIM_SECS))]
    pub ttl_secs: Option<u64>,
    /// Why, shown to anyone it blocks.
    #[schemars(length(max = 512))]
    pub note: Option<String>,
    /// Who to claim as.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
}

/// `phux_claim_renew`: extend one live acquisition.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimRenewRequest {
    /// Exact fence returned by the acquisition, shared by all its paths.
    #[schemars(range(min = 1, max = i64::MAX))]
    pub fence: i64,
    /// Lapse this many seconds from now. Default 3600, at most 86400.
    #[schemars(range(min = 1, max = MAX_CLAIM_SECS))]
    pub ttl_secs: Option<u64>,
    /// Who holds the claim.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
}

/// `phux_claim_release`: end one acquisition.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimReleaseRequest {
    /// Exact fence returned by the acquisition, shared by all its paths.
    #[schemars(range(min = 1, max = i64::MAX))]
    pub fence: i64,
    /// Who holds the claim.
    #[schemars(length(min = 1, max = 128), description = ADDRESS)]
    pub r#as: Option<String>,
}

/// `phux_claim_list`: the live claims, optionally filtered.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimListRequest {
    /// Only claims overlapping this absolute path.
    #[schemars(length(min = 2, max = 4096), pattern("^/"))]
    pub path: Option<String>,
    /// Only claims held by this address.
    #[schemars(length(min = 1, max = 128))]
    pub holder: Option<String>,
}
