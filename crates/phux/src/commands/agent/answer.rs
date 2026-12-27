//! `phux agent answer`: reply to a pending agent question by validated
//! choice, not by blind keystroke.
//!
//! The bytes typed are always a string the asking agent published in its
//! ask, unless `--allow-unlisted` is passed. Refusals: no live ask
//! (`no_active_ask`, also when the pane's own shell has the foreground
//! again and is not reading a line, so the asker is gone), a different question than `--id` named
//! (`ask_stale`), and an ask with no id (`ask_unidentified`). The live ask is the pane's
//! title when that is one, else the question `phux ask` reported.
//!
//! Delivery is one acknowledged `APPLY_INPUT` batch of trusted paste + Enter
//! under a fresh CSPRNG operation id. The staleness gate prevents double
//! submission: a delivered answer retitles the pane, so a second answer
//! finds no live ask.

#[cfg(test)]
mod tests;
