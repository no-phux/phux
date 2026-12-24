//! `cargo xtask`: the phux app's release, feed, packaging,
//! qualification and iOS drivers, as one typed tool that builds with the
//! client (clients/rune/.cargo/config.toml names the alias).
//!
//! Run from clients/rune: `cargo xtask <command> ...`. CI runs the built
//! binary (clients/rune/target/debug/xtask) the same way.

// A command-line tool's output is its interface.
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod android;
mod archive;
mod cli;
mod demo;
mod engine;
mod feed;
mod ios;
mod isolated;
mod launch;
mod package;
mod paths;
mod process;
mod qualify;
mod release;
#[cfg(test)]
#[path = "../../src/test_support/script.rs"]
mod script;
mod tmd;
mod wayland;

use std::process::ExitCode;

use cli::{Exit, Usage};

const USAGE: &str = "usage: cargo xtask <command> [args...]

  release                                  one step of the Rune release train
  feed build|newest|preflight|release-flags   the release rules of a rune-v tag
  bundle-tmd BINARIES NOTICES              bundle the pinned, verified tmd viewer
  configure-ubuntu-archive [APT_DIR]       use Ubuntu's canonical HTTPS archive
  package VERSION OUT_DIR [APP_DIR]        build and package Rune for this host
  qualify ARCHIVE PHUX [EVIDENCE_DIR]      launch a packaged archive, isolated
  launch BINARY PHUX [RUNS] [OUT_DIR]      time launch to an interactive terminal, gated
  qualify-wayland BINARY PHUX SOCKET SCRATCH   use the app on a headless sway
  wayland-pointer WIDTH HEIGHT WORDS...    a virtual pointer on a wlroots compositor
  wayland-ime SCRATCH BINARY PHUX SOCKET SESSION   the private-bus IME diagnostic
  demo PHUX [OUT_DIR]                      film the themes demo headless
  ios build|qualify|package-ota|serve-ota|license-sources ...   the native iOS app
  android build [--release] [--abi ABI]... --out DIR   the Android app's kit";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    match run(&command, rest) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let (code, message) = if let Some(Exit(code)) = error.downcast_ref::<Exit>() {
                (*code, String::new())
            } else if let Some(Usage(usage)) = error.downcast_ref::<Usage>() {
                (2, (*usage).to_owned())
            } else {
                (1, format!("{error:#}"))
            };
            if !message.is_empty() {
                eprintln!("{message}");
            }
            ExitCode::from(code)
        }
    }
}

fn run(command: &str, args: Vec<String>) -> anyhow::Result<u8> {
    match command {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(0)
        }
        "release" => Ok(release::main(&args)?),
        "feed" => Ok(feed::main(&args)?),
        "bundle-tmd" => Ok(tmd::main(&args)?),
        "configure-ubuntu-archive" => Ok(archive::main(&args)?),
        "package" => Ok(package::main(&args)?),
        "android" => Ok(android::main(args)?),
        "qualify" => Ok(qualify::main(&args)?),
        "launch" => Ok(launch::main(&args)?),
        "qualify-wayland" => Ok(wayland::qualify::main(&args)?),
        "wayland-pointer" => Ok(wayland::pointer::main(args)?),
        "wayland-ime" => Ok(wayland::ime::main(args)?),
        "demo" => Ok(demo::main(&args)?),
        "ios" => Ok(ios::main(args)?),
        _ => Err(Usage(USAGE).into()),
    }
}
