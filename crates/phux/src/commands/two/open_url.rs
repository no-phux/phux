//! `phux open-url` on a 2.0 server: a question whose answer is that a person
//! agreed. Their client opens the link, on the machine that they are at.

use std::process::ExitCode;
use std::time::Duration;

use phux_config::open_url::WebLink;
use phux_protocol::v2::terminal::{ASK, ASK_ARGS, AskState, Asked, LINK_SECS};
use phux_protocol::v2::{ClientLine, OPEN_LINK, WebLink as Sent};
use serde_json::json;
use tokio::time::Instant;

use super::ask::{One, read};
use super::asks::{at_of, call};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, agents, codes};
use crate::commands::OpenUrlArgs;
use crate::commands::ls::local_hostname;
use crate::commands::open_url::by_hand;
use crate::commands::update::handoff::command_at;

pub(super) async fn run(mut two: Two, args: OpenUrlArgs) -> Done {
    let link = WebLink::parse(&args.url)
        .map_err(|why| Refusal::new(codes::USAGE_ERROR, why, "", EXIT_USAGE))?;
    if !two.link.asks_about_links() {
        let version = two.link.version();
        let message = format!("the server runs an older phux ({version}), which opens no links");
        let remedy = format!("`{}` takes it along", command_at(&two.socket));
        return Err(not_opened(&message, &remedy));
    }
    let Some(block) = two.own_block().await? else {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            "this does not run in a pane, so there is nobody to ask",
            "run it in one",
            EXIT_USAGE,
        ));
    };
    if Sent::new(link.as_str()).is_err() {
        return Err(unopened("the link is over 2048 bytes", &link));
    }
    // Whoever looks elsewhere would not see it in time.
    let opens = |client: &ClientLine| {
        client.session == Some(block.session) && client.features.iter().any(|one| one == OPEN_LINK)
    };
    if !two.host().await?.clients.iter().any(|one| opens(one)) {
        return Err(unopened("no client here can open links", &link));
    }
    // Before it is asked, so that its end is not missed.
    agents::watched(&mut two, &block).await?;
    let asked = Asked {
        id: format!("open-url-{}", std::process::id()),
        question: format!("Open a link to {}?", link.host()),
        suggestions: Vec::new(),
        for_program: false,
        link: Some(link.as_str().to_owned()),
    };
    let said = call(&mut two, &block, ASK, ASK_ARGS, &asked).await?;
    let one = One {
        at: at_of(block.alias.0),
        block,
        of: read(&said)?,
    };
    let until = Instant::now() + Duration::from_secs(LINK_SECS);
    let state = match one.wait(&mut two, Some(until)).await {
        Err(late) if late.err.code == codes::TIMED_OUT => one.take_back(&mut two).await?,
        state => state?,
    };
    match state {
        AskState::Answered { answer } if answer == "yes" => {}
        AskState::Answered { .. } => return Err(not_opened("the person said no", "")),
        AskState::Open | AskState::Withdrawn => return Err(unopened("nobody answered", &link)),
    }
    if two.json {
        return Ok(crate::output::json(&json!({
            "schema_version": 1,
            "url": args.url,
            "opened": true,
        })));
    }
    Ok(ExitCode::SUCCESS)
}

fn unopened(why: &str, link: &WebLink) -> Refusal {
    not_opened(why, &by_hand(link.as_str(), &local_hostname()))
}

fn not_opened(why: &str, remedy: &str) -> Refusal {
    let message = format!("not opened: {why}");
    Refusal::new(codes::NOT_ANSWERED, message, remedy, EXIT_FAILURE)
}
