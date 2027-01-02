//! A page in a browser: the browser belongs to the server of before, so the page is
//! loaded anew, by itself.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::RunState;

use super::{Programs, Tested, crosses};
use crate::client::Client;
use crate::life::{made, session, state};
use crate::page::{opening, says, set_chrome, site};
use crate::server::until;

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_there_again_by_itself() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    set_chrome(here.home.path());
    let mut server = here.starts(&["--session", "other"])?;
    until("the server", || {
        (here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
    });
    let mut client = Client::new(&here.socket());
    let work = session(&mut client, "work");
    let open = OpenTab::of(opening(&format!("{}one", site())));
    let page = made(&client.done(&Request::open_tab(work, None, &open)));
    says(&mut client, page, "empty");
    // The second time a server hands it on that did not begin it.
    for (next, crashes) in [
        (&programs.blood, false),
        (&programs.rust, false),
        (&programs.blood, true),
        (&programs.rust, true),
    ] {
        if crashes {
            server.kill()?;
            server.wait()?;
            server = here.starts(&[])?;
        }
        crosses(&here, server.id(), next)?;
        client = Client::new(&here.socket());
        client.watch(work);
        says(&mut client, page, "empty");
        client.until("it runs", |client| {
            state(client, page) == Some(RunState::Running)
        });
    }
    drop(client);
    here.stops()?;
    server.wait()?;
    Ok(())
}
