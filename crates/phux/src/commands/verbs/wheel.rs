//! Who may type into a block, how large it is, and the signals for its
//! program: `take`, `give`, `resize` and `signal`.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client::signal::{is_dangerous, signal_document};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Hold, LeaseClaim, SizeClaim, ViewClose, ViewOpen};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{END, SIGNAL, SIGNAL_ARGS, Signal, SignalArgs as Asked, VT};
use phux_protocol::wire::frame::TerminalSignal;
use serde_json::json;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, without};
use crate::commands::attach::far::{as_written, from_here};
use crate::commands::confirm::confirmed_for;
use crate::commands::{GiveArgs, ResizeArgs, SignalArg, SignalArgs, TakeArgs};
use crate::output::quoted;

/// Only this person's clients may type into it for a while. That goes on when
/// this command is gone.
pub(super) async fn take(server: Server, args: TakeArgs) -> Done {
    let secs = u32::try_from(args.ttl.secs_ceil()).unwrap_or(u32::MAX);
    lease(server, &args.target, Hold::Take, Some(secs)).await
}

pub(super) async fn give(server: Server, args: GiveArgs) -> Done {
    lease(server, &args.target, Hold::Release, None).await
}

async fn lease(mut server: Server, target: &str, claim: Hold, secs: Option<u32>) -> Done {
    let found = server.block(target).await?;
    let request_id = server.link.number();
    let ask = LeaseClaim {
        request_id,
        caller: None,
        block: found.block,
        claim,
        for_ms: secs.map(|secs| secs.saturating_mul(1000)),
        asked_by: None,
    };
    server.link.send(ask).await?;
    server.link.finished(request_id).await?;
    if server.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "terminal_id": from_here(found.alias.0).local_id(),
            "block": found.block.block.to_string(),
            "held": secs.is_some(),
            "ttl_secs": secs,
        })));
    }
    let target = as_written(target);
    match secs {
        Some(secs) => outln!("phux: took the wheel of {target} (expires in {secs}s)"),
        None => outln!("phux: released the wheel of {target}"),
    }
    Ok(ExitCode::SUCCESS)
}

/// Show it at that size, and look what size it kept. A client that shows it
/// has it at its own size again as soon as this one is gone.
pub(super) async fn resize(mut server: Server, args: ResizeArgs) -> Done {
    let found = server.block(&args.target).await?;
    let (cols, rows) = (args.geometry.cols.get(), args.geometry.rows.get());
    let output = server.writes(&found).await?.ok_or_else(|| {
        let target = quoted(&args.target);
        let message = format!("{target} has no size in columns and rows, as a terminal has");
        let remedy = "it is as large as the tile that it is shown in";
        Refusal::new(codes::WRONG_RESOURCE_KIND, message, remedy, EXIT_USAGE)
    })?;
    let (width, height) = server.sized(&found, &output, (cols, rows)).await?;
    let held = (width, height) == (cols.into(), rows.into());
    if server.json {
        let said = crate::output::json(&json!({
            "schema_version": 1,
            "terminal_id": from_here(found.alias.0).local_id(),
            "requested": { "cols": cols, "rows": rows },
            "applied": { "cols": width, "rows": height },
            "held": held,
        }));
        if said != ExitCode::SUCCESS {
            return Ok(said);
        }
    } else {
        outln!("{width}x{height}");
    }
    if held {
        return Ok(ExitCode::SUCCESS);
    }
    error!(
        "it is {width}x{height}, not {cols}x{rows}: a client shows it, and it has the size it is \
         drawn at there"
    );
    Ok(ExitCode::from(EXIT_FAILURE))
}

impl Server {
    /// Show it at that size for a moment, which it keeps unless a client shows
    /// it. Gives the size it has then.
    pub(super) async fn sized(
        &mut self,
        found: &wire::Match,
        output: &str,
        size: (u16, u16),
    ) -> Result<(u32, u32), LinkError> {
        let view = self.show(found, output, size).await?;
        let request_id = self.link.number();
        let claim = SizeClaim {
            request_id,
            caller: None,
            block: found.block,
            claim: Hold::Take,
            asked_by: None,
        };
        self.link.send(claim).await?;
        self.link.finished(request_id).await?;
        self.link.send(ViewClose { stream: view }).await?;
        let ended = |message| match message {
            ToClient::ViewEnd(end) if end.stream == view => Some(()),
            _ => None,
        };
        self.link.answer(request_id, ended).await?;
        let blocks = self.link.blocks_of(found.session).await?;
        let mut blocks = blocks.iter();
        let kept = blocks.find(|view| view.block.key == found.block.block);
        let kept = kept.and_then(|view| view.size.as_ref());
        Ok(kept.map_or((0, 0), |kept| (kept.size.width, kept.size.height)))
    }

    /// Open a view of a terminal's screen.
    async fn show(
        &mut self,
        of: &wire::Match,
        output: &str,
        (cols, rows): (u16, u16),
    ) -> Result<StreamId, LinkError> {
        let request_id = self.link.number();
        let open = ViewOpen {
            request_id,
            caller: None,
            block: of.block,
            output: output.to_owned(),
            formats: vec![VT.to_owned()],
            size: Some(wire::Size {
                width: cols.into(),
                height: rows.into(),
                unit: wire::SizeUnit::Cells.into(),
                cell: None,
            }),
            after_log: None,
            after_run: None,
            after: None,
            only_looks: None,
            up: None,
            answers: None,
            scale: None,
            gives_way: None,
            asked_by: None,
        };
        self.link.send(open).await?;
        let opened = |message| match message {
            ToClient::ViewOpened(view) if view.request_id == request_id => Some(view.stream),
            _ => None,
        };
        self.link.answer(request_id, opened).await
    }
}

pub(super) async fn signal(mut server: Server, args: SignalArgs) -> Done {
    let (target, name) = (args.target.as_str(), args.signal.name());
    let instead = "leave it out, and see with `phux ls` what is still there";
    without(&[("--idempotency-key", args.idempotency_key.is_some(), instead)])?;
    let found = server.block(target).await?;
    let is_dangerous = is_dangerous(TerminalSignal::from(args.signal));
    if is_dangerous
        && let Err(code) =
            confirmed_for(server.json, args.yes, &format!("signal {target} ({name})"))
    {
        return Ok(code);
    }
    let (method, signal) = method(args.signal);
    let asked = serde_json::to_vec(&Asked { signal })
        .map_err(|why| Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE))?;
    let asked = wire::Opaque::new(SIGNAL_ARGS, asked);
    server
        .link
        .call_block(found.block, method, asked, is_dangerous)
        .await?;
    if server.json {
        return Ok(crate::output::json(&signal_document(
            &as_written(target),
            name,
        )));
    }
    outln!("phux: signalled {} ({name})", as_written(target));
    Ok(ExitCode::SUCCESS)
}

const fn method(signal: SignalArg) -> (&'static str, Signal) {
    match signal {
        SignalArg::Interrupt => (SIGNAL, Signal::Interrupt),
        SignalArg::Freeze => (SIGNAL, Signal::Freeze),
        SignalArg::Resume => (SIGNAL, Signal::Resume),
        SignalArg::Terminate => (END, Signal::Terminate),
        SignalArg::Kill => (END, Signal::Kill),
    }
}
