//! Command dispatch, wire ordering, policy, listeners, and adversarial protocol tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]

mod byc_6_5_keystroke_merge_order;
mod command_dispatch;
mod command_isolation;
mod credentials;
mod frame_too_large;
mod native_integrations;
mod newer_client;
mod newer_client_commands;
mod newer_client_hello;
mod newer_client_strict;
mod newer_client_values;
mod open_listener;
mod policy_deny;
mod typed_resume;
mod web_caps_image_gate;
