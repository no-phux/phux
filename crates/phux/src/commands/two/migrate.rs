//! `phux migrate` on a 2.0 server: where the agent opens that does the work.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionLifetime;
use phux_protocol::wire::frame::AttachTarget;
use serde_json::{Value, json};

use super::launch::pane_id;
use super::open::{ToMake, attrs_at, beside, make_terminal, opening};
use super::{Refusal, Two, there};
use crate::commands::SpawnSplit;
use crate::commands::new::unique_session_name;

/// What was opened, for a document. A person who was shown it is done once
/// they leave: that is `Err`.
type Opened = Result<Value, ExitCode>;

/// Run `argv` in `dir` beside this pane, or in a new session. `None` when
/// `socket` is not one of a 2.0 server.
pub(crate) fn migrate(argv: Vec<String>, dir: PathBuf, socket: PathBuf) -> Option<Opened> {
    let (runtime, two) = there(socket, true)?;
    let opened = two.and_then(|two| runtime.block_on(two.migrates(argv, dir)));
    // A read of the terminal may still wait for a key.
    runtime.shutdown_background();
    Some(opened.unwrap_or_else(|why| Err(why.emit(crate::json_output_requested()))))
}

impl Two {
    async fn migrates(mut self, argv: Vec<String>, dir: PathBuf) -> Result<Opened, Refusal> {
        if self.own_block().await?.is_some() {
            return self.beside_this(argv, dir).await.map(Ok);
        }
        let name = unique_session_name(&self.session_names().await?, "migrate");
        let attrs = attrs_at(&dir);
        let tab = OpenTab::of(opening(argv, Some(dir), Vec::new(), None)?);
        let lifetime = SessionLifetime::Persistent;
        let create = Request::create_session(name.clone(), lifetime, attrs, &[tab]);
        let applied = self.make(None, &create).await?;
        if !self.json && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            return self
                .present(AttachTarget::ByName(name), None, false)
                .await
                .map(Err);
        }
        let pane = pane_id(&self.made(&applied).await?)?;
        if !self.json {
            outln!("Your agent is migrating your config in session {name}. Watch it with:");
            outln!("  phux attach {name}");
        }
        Ok(Ok(json!({ "session": name, "pane": format!("@{pane}") })))
    }

    /// To the right of the pane this was typed in.
    async fn beside_this(mut self, argv: Vec<String>, dir: PathBuf) -> Result<Value, Refusal> {
        let at = beside(&mut self, "self", SpawnSplit::Vertical, 0.5).await;
        let want = ToMake {
            argv,
            cwd: Some(dir),
            env: Vec::new(),
            restore: None,
            keep: false,
            operation: None,
            at,
        };
        let pane = pane_id(&make_terminal(&mut self, want).await?)?;
        if !self.json {
            outln!("Your agent is migrating your config in @{pane}, to the right.");
        }
        Ok(json!({ "pane": format!("@{pane}") }))
    }
}
