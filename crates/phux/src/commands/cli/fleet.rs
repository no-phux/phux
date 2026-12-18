use std::path::PathBuf;

use usage::{Args, Subcommands};

/// Sign, combine, and verify fleet reports
///
/// Every command prints JSON. `combine` and `verify` read one JSON object
/// per line (NDJSON) from standard input.
#[derive(Debug, Args)]
#[usage(
    example = "phux fleet keygen --key node.key",
    example = "phux fleet report --key node.key --source node --round \"$ROUND\""
)]
pub(crate) struct FleetArgs {
    #[usage(subcommand)]
    pub(crate) command: FleetCommand,
}

impl FleetArgs {
    pub(crate) const fn socketless_verb(&self) -> Option<&'static str> {
        match self.command {
            FleetCommand::Keygen { .. } => Some("fleet keygen"),
            FleetCommand::Report { .. } => None,
            FleetCommand::Combine { .. } => Some("fleet combine"),
            FleetCommand::Verify { .. } => Some("fleet verify"),
        }
    }
}

#[derive(Debug, Subcommands)]
pub(crate) enum FleetCommand {
    /// Generate a signing key
    Keygen {
        /// Where to write the private key.
        #[usage(long, value_name = "PATH")]
        key: PathBuf,
    },
    /// Sign a report from the server
    Report {
        /// Private signing key.
        #[usage(long, value_name = "PATH")]
        key: PathBuf,
        /// Name of the reporting source.
        #[usage(long, value_name = "NAME")]
        source: String,
        /// Fresh 32-digit hexadecimal round ID chosen by the verifier.
        #[usage(long, value_name = "ID")]
        round: String,
    },
    /// Combine NDJSON reports from standard input and sign the result
    Combine {
        /// Policy for verifying the input reports.
        #[usage(long, value_name = "PATH")]
        policy: PathBuf,
        /// Expected round.
        #[usage(long, value_name = "ID")]
        round: String,
        /// Private signing key.
        #[usage(long, value_name = "PATH")]
        key: PathBuf,
        /// Name of the source signing the combined report.
        #[usage(long, value_name = "NAME")]
        source: String,
    },
    /// Verify NDJSON reports from standard input
    Verify {
        /// Policy for verifying the input reports.
        #[usage(long, value_name = "PATH")]
        policy: PathBuf,
        /// Expected round.
        #[usage(long, value_name = "ID")]
        round: String,
    },
}
