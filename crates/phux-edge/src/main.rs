//! The edge of `phuxd`, which starts it. See the crate's README.

use std::process::ExitCode;

fn main() -> ExitCode {
    phux_edge::process::main(std::env::args_os().skip(1))
}
