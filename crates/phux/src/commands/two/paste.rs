//! `phux paste` on a 2.0 server.

use phux_client::send_keys::{PastedDocument, SentDocument, submit_events};
use phux_protocol::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};

use super::send_keys::{after, quiet};
use super::{Done, Two};
use crate::commands::PasteArgs;
use crate::commands::paste::payload;
use crate::commands::send_keys::report_receipt;

pub(super) async fn run(mut two: Two, args: PasteArgs) -> Done {
    let found = two.tagged(&args.target).await?;
    let data = payload(args.text)?;
    let trust = if args.untrusted {
        PasteTrust::Untrusted
    } else {
        PasteTrust::Trusted
    };
    let events = if args.submit {
        submit_events(without_last_newline(data), trust)
    } else {
        vec![InputEvent::Paste(PasteEvent { trust, data })]
    };
    let quiet = quiet(args.when_quiet, args.timeout);
    for (at, one) in found.iter().enumerate() {
        let sent = two.type_in(one, &events, quiet, None).await;
        sent.map_err(|why| after(&found[..at], why))?;
    }
    let panes: Vec<_> = found
        .iter()
        .map(|one| ResourceId::local(one.alias.0))
        .collect();
    let receipt = PastedDocument {
        sent: SentDocument::new(&panes, events.len()),
        untrusted: args.untrusted,
    };
    Ok(report_receipt(two.json, &receipt))
}

/// `Enter` stands for it.
fn without_last_newline(mut data: Vec<u8>) -> Vec<u8> {
    if data.last() == Some(&b'\n') {
        data.pop();
        if data.last() == Some(&b'\r') {
            data.pop();
        }
    }
    data
}
