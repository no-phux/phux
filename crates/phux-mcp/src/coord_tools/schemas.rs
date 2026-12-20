//! Input schemas of the coordination tools.

use phux_work::{
    ClaimListRequest, ClaimReleaseRequest, ClaimRenewRequest, ClaimTakeRequest, MailAckRequest,
    MailReadRequest, MailSendRequest,
};
use serde_json::Value;

use crate::cli_tools::typed_schema;

pub(super) fn mail_send_schema() -> Value {
    typed_schema::<MailSendRequest>(
        "phux_mail_send",
        "Send a message to other agents on this host, or across its hub. Mail is stored in the \
         host's work store, the hub's when this host joined one, and survives restarts. Nothing is typed into a recipient's terminal: its harness \
         integration puts the mail in the agent's conversation, at once for Pi, OMP and \
         OpenCode, at the agent's next hook for Claude Code and Grok. Address agents by pane \
         (`@749`) or labelled pane (`pi@749`), led by `hub/` or a satellite name such as \
         `min-api/` for one on another host; find them with phux_agent_list. You speak as \
         your own pane. Reply in the same `thread`. Result: `{schema: \"phux.coord/v1\", mail: \
         {id, thread, from, to, body, created_at}, operation_id, scope, replayed}`. \
         Supply operation_id for durable identical retries in this work store. It is separate \
         from idempotency_key, which owns only this adapter invocation. After an uncertain \
         result, a new adapter key may observe an explicit replay with the same mail \
         operation_id and identical sender/recipients/thread/body; never silently mint a new durable id.",
    )
}

pub(super) fn mail_read_schema() -> Value {
    typed_schema::<MailReadRequest>(
        "phux_mail_read",
        "Read your mail, oldest first, and mark it read. By default only unread messages sent to \
         you; `thread` narrows to one thread and then also shows what you sent there; `all` \
         includes messages already read; `peek` leaves them unread. Result: `{schema: \
         \"phux.coord/v1\", reader, mail: [{id, thread, from, to, body, created_at, read_at, \
         acked_at}]}`. To confirm receipt to the sender, reply with phux_mail_send in the same thread.",
    )
}

pub(super) fn mail_ack_schema() -> Value {
    typed_schema::<MailAckRequest>(
        "phux_mail_ack",
        "Mark a message read and handled in your inbox without notifying the sender. Repeating is harmless. \
         Fails with `mail_not_found` when the message was not sent to you.",
    )
}

pub(super) fn claim_take_schema() -> Value {
    typed_schema::<ClaimTakeRequest>(
        "phux_claim_take",
        "Claim absolute paths before working there, so other agents know to leave them alone. A \
         claim covers its path and everything under it. All paths are claimed or none. An \
         exclusive claim (default) conflicts with any overlapping acquisition; \
         `shared` claims coexist. Taking never renews an existing lease, even at the same \
         address. Every path in one acquisition shares its fence. A CONFLICT IS AN \
         ANSWER, NOT AN ERROR: branch on `claim.outcome` (`granted` or `conflict`); a conflict \
         lists the holders, so mail them. Claims are advisory and lapse after `ttl_secs` \
         (default 3600, at most 86400). Result: `{schema: \"phux.coord/v1\", holder, claim: \
         {outcome, claims: [{path, holder, exclusive, fence, note, expires_at}]}}`.",
    )
}

pub(super) fn claim_renew_schema() -> Value {
    typed_schema::<ClaimRenewRequest>(
        "phux_claim_renew",
        "Renew precisely the live acquisition at this holder and fence. Paths, sharing mode \
         and note are unchanged; its whole path set renews atomically. An expired, foreign \
         or superseded receipt fails with claim_not_found and never acquires anew. \
         Result: {schema: phux.coord/v1, holder, claims: [...] }.",
    )
}

pub(super) fn claim_release_schema() -> Value {
    typed_schema::<ClaimReleaseRequest>(
        "phux_claim_release",
        "Release precisely the acquisition at this holder and fence, including every path \
         it acquired. Stale or repeated cleanup returns released=0 and cannot remove a \
         replacement. No name-only, path-only or release-all mutation is supported. \
         Result: {schema: phux.coord/v1, holder, released}.",
    )
}

pub(super) fn claim_list_schema() -> Value {
    typed_schema::<ClaimListRequest>(
        "phux_claim_list",
        "List live claims, optionally only those overlapping an absolute `path` or held by \
         `holder`. READ-ONLY. Check before starting work in a shared checkout. Result: \
         `{schema: \"phux.coord/v1\", claims: [...]}`.",
    )
}
