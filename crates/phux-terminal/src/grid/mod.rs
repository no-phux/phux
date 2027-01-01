//! Synthesize a `TERMINAL_SNAPSHOT` `vt_replay_bytes` blob from a
//! `libghostty_vt::Terminal`.
//!
//! See [`synthesizer::SnapshotSynthesizer`] for the main entry point.

pub mod synthesizer;

pub use synthesizer::{
    RowCount, SCROLLBACK_ALL, SnapshotBytes, SnapshotSynthesizer, SynthesisError, synthesize,
    text_block,
};
