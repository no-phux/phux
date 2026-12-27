//! Held commands (ADR-0128, `docs/agents.md#safety`). A held command waits
//! on the requester's own connection and, when approved, runs exactly as the
//! requester's dispatch would have, rechecked against the requester's grant;
//! the approver's grant is never used to run anything.
