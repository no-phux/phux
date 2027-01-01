//! `web`: the door of `phux web`. Whoever wanted it has become this program, so
//! that the server takes it for them, and it ends with their terminal.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::blocks::Link;

use super::Secrets;
use super::words::Words;
use crate::commands::build_cli_runtime;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::web::{self, Page, Web};
use crate::exit_codes::EXIT_FAILURE;

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let socket = PathBuf::from(words.needs("--socket")?);
    let page = PathBuf::from(words.needs("--page")?);
    let port = words.number("--port")?;
    let session = words.value("--session")?;
    let opens = !words.is("--no-open");
    words.end()?;
    let no = |why: String| Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE);
    let done = build_cli_runtime()
        .map_err(|why| no(format!("web: {why}")))
        .and_then(|runtime| {
            runtime.block_on(async {
                let link = Link::connect(&socket, "phux").await;
                let link = link.map_err(|why| no(why.to_string()))?;
                let asker = link.asker().clone();
                // It makes connections of its own.
                drop(link);
                web::run(Web {
                    socket,
                    asker,
                    page: page_at(&page),
                    session,
                    port,
                    opens,
                })
                .await
            })
        });
    Ok(done.unwrap_or_else(|why| why.emit(false)))
}

/// A directory, or the one file that phux carries.
fn page_at(path: &Path) -> Result<Page, &'static str> {
    if path.is_dir() {
        return Page::named(path.to_owned());
    }
    let page = std::fs::read(path).map_err(|_| "the page for a browser can't be read")?;
    Page::packed(page)
}
