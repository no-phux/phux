//! The server from outside: the real process, its socket, and the
//! records a client keeps.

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
mod agent_fresh;
mod agent_log;
mod agent_start;
mod agents;
mod agents_there;
mod agreed;
mod answers;
mod around;
mod ask_wait;
mod asks;
mod audited;
mod audited_first;
mod begins;
mod beside;
mod box_there;
mod browser_cert;
mod browsers;
mod building;
mod busy;
mod by_address;
mod came;
mod care;
mod chats;
mod cli;
mod cli_asks;
mod cli_watch;
mod client;
mod client_log;
mod clipboard;
mod colors;
mod copies;
mod creators;
mod cut;
mod damage;
mod data;
mod devices;
mod dialogs;
mod door;
mod edge_again;
mod enrolled;
mod far_tiles;
mod far_verbs;
mod files;
mod first_use;
mod for_reader;
mod forward_calls;
mod forwards;
mod full_disk;
mod goes_on;
mod grants;
mod guests;
mod held;
mod history;
mod hooks;
mod input;
mod joined;
mod keep;
mod keys;
mod known;
mod lease;
mod leaves;
mod life;
mod line;
mod looks;
mod lua;
mod lua_windows;
#[cfg(target_os = "macos")]
mod mac_screen;
mod mcp;
mod migrate;
mod mission;
mod mission_auto;
mod mission_board;
mod moving;
mod newer;
mod no_server;
mod numbers;
mod open_url;
mod opened;
mod organize;
mod outlasts;
mod own_pane;
mod page;
mod person;
mod phone;
mod pictures;
mod place;
mod played;
mod plugins;
mod preview;
mod project;
mod read;
mod rec;
mod refuses;
mod relayed;
mod renamed;
mod resource;
mod retry;
mod revoked;
mod run;
mod says;
mod scripts;
mod server;
mod sessions;
mod share;
mod shared_home;
mod shell_ends;
mod shown;
mod signals;
#[cfg(target_os = "linux")]
mod soak;
mod stand_in;
mod start;
mod starting;
mod storms;
mod tags;
mod takes_over;
mod talks;
mod terminal_browser;
mod tiles;
mod upgrade;
mod verbs;
mod waited_for;
mod watch;
mod way_back;
mod ways;
mod web;
#[cfg(target_os = "linux")]
mod window;
mod withheld;
