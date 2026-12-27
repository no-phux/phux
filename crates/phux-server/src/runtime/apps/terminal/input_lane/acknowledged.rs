//! Acknowledged-input bookkeeping for `APPLY_INPUT` (ADR-0053). Admission is
//! per Terminal and the completion wait has its own thread (phux-w7z2.58), so
//! one pane whose child stopped reading cannot freeze others; at most one
//! operation per Terminal is unresolved, so a same-id retry never writes twice.

#[cfg(test)]
mod tests;
