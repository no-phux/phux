//! `cargo xtask`: the phone apps' iOS and Android drivers, as one typed tool
//! that builds with the client (clients/rune/.cargo/config.toml names the alias).
//!
//! Run from clients/rune: `cargo xtask <command> ...`. CI runs the built
//! binary (clients/rune/target/debug/xtask) the same way.

// A command-line tool's output is its interface.
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod android;
mod cli;
mod engine;
mod ios;
mod paths;
mod process;
#[cfg(test)]
#[path = "../../src/test_support/script.rs"]
mod script;

use std::process::ExitCode;

use cli::{Exit, Usage};

const USAGE: &str = "usage: cargo xtask <command> [args...]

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
        "android" => Ok(android::main(args)?),
        "ios" => Ok(ios::main(args)?),
        _ => Err(Usage(USAGE).into()),
    }
}
