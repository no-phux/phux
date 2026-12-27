//! The 2.0 server from outside: the real process, its socket, and the
//! records a 2.0 client keeps.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    reason = "integration tests"
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/crossing.rs"]
mod crossing;
#[path = "../common/paired.rs"]
mod paired;
#[path = "../common/runner.rs"]
mod runner;

mod again;
mod agent_log;
mod agent_start;
mod agents;
mod agreed;
mod ask_wait;
mod asks;
mod attach;
mod audited;
mod away;
mod bar;
mod box_there;
mod came;
mod care;
mod change;
mod cli;
mod cli_asks;
mod cli_watch;
mod client;
mod clipboard;
mod colors;
mod commands;
mod copy;
mod creators;
mod damage;
mod data;
mod desk;
mod devices;
mod dialogs;
mod door;
mod far_tiles;
mod files;
mod for_reader;
mod forward_calls;
mod forwards;
mod goes_on;
mod history;
mod input;
mod keep;
mod keys;
mod lease;
mod life;
mod line;
mod looks;
mod lua;
mod mcp;
mod migrate;
mod moving;
mod no_server;
mod open;
mod open_url;
mod outlasts;
mod own_pane;
mod page;
mod person;
mod phone;
mod pictures;
mod place;
mod plugins;
mod read;
mod rec;
mod resource;
mod retry;
mod run;
mod says;
mod scripts;
mod server;
mod sessions;
mod signals;
#[cfg(target_os = "linux")]
mod soak;
mod start;
mod tags;
mod tiles;
mod upgrade;
mod verbs;
mod watch;
mod ways;
