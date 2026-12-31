//! `phux clients`.

use usage::Args;

use super::JsonOpt;

/// List who is connected and what each one shows
#[derive(Debug, Args)]
#[usage(
    long_about = "List who is connected and what each one shows\n\n\
            One line per client: its number, its name, the device it says it runs on, \
            and the session and pane it shows. One that shows nothing, as an app in the \
            background or a command, is listed without them. This command leaves itself \
            out.\n\n\
            See also: `phux watch --clients` tells when one shows something else.",
    example = "phux clients",
    example = "phux clients --json | jq '.clients[].viewing'"
)]
pub(crate) struct ClientsArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}
