//! Who may type into a block, how large it is, and the signals for its
//! program, on a 2.0 server: `take`, `give`, `resize` and `signal`.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client::signal::{is_dangerous, signal_document};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Hold, LeaseClaim, SizeClaim, ViewClose, ViewOpen};
use phux_protocol::v2::server::{Failure, ToClient};
use phux_protocol::v2::terminal::{
    END, SCREEN, SIGNAL, SIGNAL_ARGS, Signal, SignalArgs as Asked, VT,
};
use phux_protocol::wire::frame::TerminalSignal;
use serde_json::json;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, without};
use crate::commands::confirm::confirmed_for;
use crate::commands::{GiveArgs, ResizeArgs, SignalArg, SignalArgs, TakeArgs};
use crate::output::quoted;

/// Only this person's clients may type into it for a while. That goes on when
/// this command is gone.
pub(super) async fn take(two: Two, args: TakeArgs) -> Done {
    let secs = u32::try_from(args.ttl.secs_ceil()).unwrap_or(u32::MAX);
    lease(two, &args.target, Hold::Take, Some(secs)).await
}

pub(super) async fn give(two: Two, args: GiveArgs) -> Done {
    lease(two, &args.target, Hold::Release, None).await
}

async fn lease(mut two: Two, target: &str, claim: Hold, secs: Option<u32>) -> Done {
    let found = two.block(target).await?;
    let request_id = two.link.number();
    let ask = LeaseClaim {
        request_id,
        caller: None,
        block: found.block,
        claim,
        for_ms: secs.map(|secs| secs.saturating_mul(1000)),
        asked_by: None,
    };
    two.link.send(ask).await?;
    two.link.finished(request_id).await?;
    if two.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "terminal_id": found.alias.0,
            "block": found.block.block.to_string(),
            "held": secs.is_some(),
            "ttl_secs": secs,
        })));
    }
    match secs {
        Some(secs) => outln!("phux: took the wheel of {target} (expires in {secs}s)"),
        None => outln!("phux: released the wheel of {target}"),
    }
    Ok(ExitCode::SUCCESS)
}

/// Show it at that size, and look what size it kept. A client that shows it
/// has it at its own size again as soon as this one is gone.
pub(super) async fn resize(mut two: Two, args: ResizeArgs) -> Done {
    let found = two.block(&args.target).await?;
    let (cols, rows) = (args.geometry.cols.get(), args.geometry.rows.get());
    let (width, height) = match two.sized(&found, (cols, rows)).await {
        Err(LinkError::Refused(why)) if why.outcome == Failure::NoFormat.into() => {
            let message = format!("{} is no terminal", quoted(&args.target));
            let remedy = "only a terminal has a size in columns and rows";
            return Err(Refusal::new(
                codes::USAGE_ERROR,
                message,
                remedy,
                EXIT_USAGE,
            ));
        }
        sized => sized?,
    };
    let held = (width, height) == (cols.into(), rows.into());
    if two.json {
        let said = crate::output::json(&json!({
            "schema_version": 1,
            "terminal_id": found.alias.0,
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

impl Two {
    /// Show it at that size for a moment, which it keeps unless a client shows
    /// it. Gives the size it has then.
    pub(super) async fn sized(
        &mut self,
        found: &wire::Match,
        size: (u16, u16),
    ) -> Result<(u32, u32), LinkError> {
        let view = self.show(found, size).await?;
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
        (cols, rows): (u16, u16),
    ) -> Result<StreamId, LinkError> {
        let request_id = self.link.number();
        let open = ViewOpen {
            request_id,
            caller: None,
            block: of.block,
            output: SCREEN.to_owned(),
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

pub(super) async fn signal(mut two: Two, args: SignalArgs) -> Done {
    let (target, name) = (args.target.as_str(), args.signal.name());
    let instead = "leave it out, and see with `phux ls` what is still there";
    without(&[("--idempotency-key", args.idempotency_key.is_some(), instead)])?;
    let found = two.block(target).await?;
    let is_dangerous = is_dangerous(TerminalSignal::from(args.signal));
    if is_dangerous
        && let Err(code) = confirmed_for(two.json, args.yes, &format!("signal {target} ({name})"))
    {
        return Ok(code);
    }
    let (method, signal) = method(args.signal);
    let asked = serde_json::to_vec(&Asked { signal })
        .map_err(|why| Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE))?;
    let asked = wire::Opaque::new(SIGNAL_ARGS, asked);
    two.link
        .call_block(found.block, method, asked, is_dangerous)
        .await?;
    if two.json {
        return Ok(crate::output::json(&signal_document(target, name)));
    }
    outln!("phux: signalled {target} ({name})");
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
