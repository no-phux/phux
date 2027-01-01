//! The edge of `phuxd` and of the command line, which start it. See the README of
//! `phux-edge`.

use std::process::ExitCode;

fn main() -> ExitCode {
    phux_pairing::program::main(std::env::args_os().skip(1))
}
