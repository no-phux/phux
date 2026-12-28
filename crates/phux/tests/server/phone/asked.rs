//! What an agent asks, answered from the phone.

use std::error::Error;

use phux_client::blocks::{Once, same};
use phux_client_core::blocks::Ask;
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::{OperationId, Reply};

use super::between::Between;
use super::{Block, Paired, Phone, Tested};
use crate::line::Computer;

impl Phone {
    /// The question of a block, and which block that is.
    pub fn is_asked(&mut self, session: SessionKey) -> (BlockKey, Ask) {
        self.until("a question", |phone| {
            phone.computer.records(|records| {
                let view = records.session(session)?;
                view.blocks().find_map(|block| {
                    let asked = view.live_of(block.key)?.asks.first()?;
                    Some((block.key, asked.clone()))
                })
            })
        })
    }
}

/// Start an agent that asks something, then writes down what it is told.
pub fn an_agent_asks(here: &Computer) -> Tested {
    let agent = here.home.path().join("claude");
    std::fs::copy("/bin/sh", &agent)?;
    let agent = agent.to_str().ok_or("not text")?;
    let script = "stty -icanon; printf '\\033]2;phux-ask[go]:Go on\\033\\\\'; read go; \
                  printf '\\033]2;done\\033\\\\'; echo \"go $go\" >>got; \
                  while read line; do echo \"$line\" >>got; done";
    here.does(&["spawn", "--session", "work", "--", agent, "-c", script])
}

pub fn answers(phone: &Phone, block: Block, asked: &Ask) -> Result<OperationId, Box<dyn Error>> {
    Ok(phone.computer.once(Once::Answer {
        block: block.of,
        ask: same(&asked.id)?,
        revision: asked.revision,
        reply: Reply::Text("yes".to_owned()),
    }))
}

/// As a person does from the inbox.
#[test]
fn a_question_is_answered_once_though_the_network_goes() -> Tested {
    let mut paired = Paired::new()?;
    an_agent_asks(&paired.here)?;
    let between = Between::udp(paired.quic)?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", between.at))?)?;
    let session = phone.shows();
    phone.is_back();
    let (key, asked) = phone.is_asked(session);
    let block = phone.opens_block(key)?;
    // It arrives, and the phone never hears so.
    between.loses_answers();
    let answer = answers(&phone, block, &asked)?;
    paired.here.has("go yes\n");
    between.changes();
    phone.computer.look();
    phone.is_back();
    phone.are_done(vec![answer]);
    let keys = phone.types(block, "a line");
    phone.are_done(keys);
    paired.here.has("go yes\na line\n");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
