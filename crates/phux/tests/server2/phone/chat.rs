//! What an agent's hooks tell the server, read on the phone.

use phux_client_core::session::agent_stream::parse_records;
use phux_core::block::BlockKey;
use phux_protocol::v2::Change;
use phux_protocol::v2::agent::{CREATOR, Page, READ, READ_ARGS, RECORDED, Read};

use super::{News, Paired, Phone, Tested, ToClient, same, wire};

const AGENT: [&str; 5] = ["agent", "session", "open", "--provider", "claude"];

#[test]
fn what_an_agent_said_is_read_and_followed() -> Tested {
    let paired = Paired::new()?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    let here = phone.shows();
    let shell = phone.opens(here)?.block;
    let runs_in: BlockKey = same(&shell.block)?;
    let say = |text: &str| {
        let data = serde_json::json!({ "text": text }).to_string();
        let emit = ["agent", "emit", "@1", "--type", "prompt", "--data", &data];
        paired.here.does(&emit).map(drop)
    };
    paired.here.does(&[&AGENT[..], &["@1"]].concat())?;
    say("first")?;
    let log = phone.until("its session", |phone| {
        phone.computer.records(|records| {
            let view = records.session(here)?;
            let mut bound = view
                .blocks()
                .filter(|block| block.bound_to == Some(runs_in));
            let session = bound.find(|block| block.made_by.creator.as_str() == CREATOR)?;
            Some(session.key)
        })
    });
    let log = wire::BlockRef {
        host: shell.host,
        block: same(&log)?,
    };
    let read = Read {
        after: None,
        tail: Some(512),
    };
    let read = wire::Opaque::new(READ_ARGS, serde_json::to_vec(&read)?);
    let page: Page = phone.reads_of(wire::Target::Block(log), READ, read)?;
    assert_eq!((page.before, page.records.len()), (0, 1));

    say("second")?;
    let record = phone.hears("the next", |news| {
        let News::Said(said) = news else { return None };
        let ToClient::EventSent(event) = &**said else {
            return None;
        };
        let Some(Change::Custom { block, name }) = event.event.change.known() else {
            return None;
        };
        assert_eq!((*block, name.as_str()), (log.block, RECORDED));
        parse_records(&event.body.as_ref()?.bytes)
            .ok()?
            .pop()
            .filter(|record| record.seq == 2)
    });
    assert_eq!(record.data["text"], "second");
    paired.here.stops()?;
    let mut server = paired.server;
    server.wait()?;
    Ok(())
}
