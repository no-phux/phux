//! The 2.0 server from outside: the real process, its socket, and the
//! records a 2.0 client keeps.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

mod asks;
mod attach;
mod away;
mod bar;
mod change;
mod cli;
mod client;
mod colors;
mod commands;
mod copy;
mod desk;
mod history;
mod input;
mod keys;
mod lease;
mod life;
mod looks;
mod open;
mod person;
mod pictures;
mod place;
mod read;
mod retry;
mod says;
mod server;
mod sessions;
mod signals;
mod verbs;
mod watch;
