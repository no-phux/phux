//! The guard's third outcome, Hold (ADR-0128, `docs/agents.md#safety`): for
//! a request [`super::enforce`] admitted, whether a verb it needs is
//! reachable only through a holding clause (`?signal`, `?terminate`, or
//! `?input` on a control selector). A held command waits for a decision; a
//! held verb on any other frame is refused.
