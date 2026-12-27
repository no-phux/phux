//! `phux.unseen/v1`: what happened in a pane since anyone last looked
//! (`docs/scripting.md#unseen-marks`).
//!
//! Output, a bell and an agent finishing set it, unless some attached view
//! reports showing the pane (`phux.in-view/v1`). Coming into view, or a
//! client's `DELETE_METADATA`, sets it to `seen` for everyone.

#[cfg(test)]
mod tests;
