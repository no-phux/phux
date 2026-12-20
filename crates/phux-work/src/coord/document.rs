//! The `phux.coord/v1` documents `phux mail` and `phux claim` print with
//! `--json` and their MCP tools return. Each type's JSON Schema is that
//! tool's published output schema, so the two cannot drift.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;

use super::{Claim, ClaimOutcome, Mail};
use crate::id::OperationId;

/// Tags every coordination document.
#[derive(Debug, Clone, Copy, Serialize)]
pub enum CoordSchema {
    /// The only version.
    #[serde(rename = "phux.coord/v1")]
    V1,
}

/// A constant, not a one-variant enum.
impl JsonSchema for CoordSchema {
    fn schema_name() -> Cow<'static, str> {
        "CoordSchema".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "const": "phux.coord/v1" })
    }
}

/// Where a mail `operation_id` is durable: this work store.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", rename = "work_store")]
pub struct WorkStoreScope {}

/// The derive drops a struct's serde tag, which is all this one holds.
impl JsonSchema for WorkStoreScope {
    fn schema_name() -> Cow<'static, str> {
        "WorkStoreScope".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "properties": { "kind": { "type": "string", "const": "work_store" } },
            "required": ["kind"]
        })
    }
}

/// `mail send`: the stored message.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MailSendDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// The stored message.
    pub mail: Mail,
    /// Durable identity in the local work store; not an adapter receipt.
    #[schemars(with = "String", regex(pattern = "^[0-9a-f]{32}$"))]
    pub operation_id: OperationId,
    /// Where `operation_id` is durable.
    pub scope: WorkStoreScope,
    /// True when the operation id was already on disk and nothing changed.
    pub replayed: bool,
}

/// `mail read`: the reader's mail.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MailReadDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// Whose mail.
    pub reader: String,
    /// Matching messages, oldest first.
    pub mail: Vec<Mail>,
}

/// `mail ack`: the acknowledged message.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MailAckDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// The message as its reader now sees it.
    pub mail: Mail,
}

/// `claim take`: every path granted, or the leases in the way.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ClaimTakeDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// Address that asked.
    pub holder: String,
    /// The acquisition's outcome.
    pub claim: ClaimOutcome,
}

/// `claim renew`: the renewed acquisition's paths.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ClaimRenewDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// Address that holds the lease.
    pub holder: String,
    /// Every path of the acquisition, with its new expiry.
    pub claims: Vec<Claim>,
}

/// `claim release`: how many paths were freed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ClaimReleaseDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// Address that held the lease.
    pub holder: String,
    /// Paths freed; zero when already released or expired.
    pub released: u64,
}

/// `claim list`: live claims.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ClaimListDocument {
    /// Document tag.
    pub schema: CoordSchema,
    /// Live claims matching the filter.
    pub claims: Vec<Claim>,
}
