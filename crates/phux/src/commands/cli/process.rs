use usage::{Args, Subcommands};

/// Start, inspect or stop a local process
///
/// Commands use the local server socket and print JSON. Creation does
/// not confirm startup, and accepting a stop does not confirm exit.
#[derive(Debug, Args)]
#[usage(
    example = "phux process create --session KEY --operation ID --cwd / -- /bin/true",
    example = "phux process operation --session KEY --operation ID",
    example = "phux process stop --yes --operation NEW_ID --execution-json 'EXECUTION_REF'"
)]
pub(crate) struct ProcessArgs {
    #[usage(subcommand)]
    pub(crate) action: ProcessAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ProcessAction {
    /// Start a program directly without a terminal
    Create {
        /// Destination session key.
        #[usage(long, value_name = "KEY")]
        session: String,
        /// Caller-supplied nonzero ID (32 hexadecimal digits) for this request.
        #[usage(long, value_name = "ID")]
        operation: String,
        /// Absolute working directory.
        #[usage(long, value_name = "DIR")]
        cwd: String,
        /// Absolute program path and literal arguments after `--`.
        #[usage(value_name = "ARGV", trailing_var_arg, required)]
        argv: Vec<String>,
    },
    /// Look up a creation receipt without starting another process
    Operation {
        /// Original destination session key.
        #[usage(long, value_name = "KEY")]
        session: String,
        /// Same 32 hexadecimal digits supplied to `process create`.
        #[usage(long, value_name = "ID")]
        operation: String,
    },
    /// Force-stop exactly one process execution (SIGKILL)
    Stop {
        /// Confirm the forced stop without prompting. Required when stdin is not a terminal.
        #[usage(long)]
        yes: bool,
        /// New nonzero ID (32 hexadecimal digits). Reuse it for retries.
        #[usage(long, value_name = "NEW_ID")]
        operation: String,
        /// The `execution_ref` JSON object from a process receipt.
        #[usage(long, value_name = "EXECUTION_REF")]
        execution_json: String,
    },
}
