//! Heavy stress storms, `#[ignore]`d into `just stress` (post-merge + nightly).

#![allow(clippy::panic, reason = "tests")]

mod stress_churn;
mod stress_output_extremes;
mod stress_resize;
mod stress_spawn_kill;
