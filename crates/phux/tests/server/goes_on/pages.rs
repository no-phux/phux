//! A page comes back with the next server, as a terminal does.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::RunState;

use super::{Home, Tested};
use crate::client::Client;
use crate::life::{made, session, state};
use crate::page::ends::{lose, maker};
use crate::page::{opening, says, shown_by_chrome, site};

/// What had it is gone too, so the server starts that first.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_comes_back_with_the_next_server() -> Tested {
    let mut home = Home::new(&shown_by_chrome())?;
    let mut client = Client::new(&home.socket());
    let work = session(&mut client, "work");
    let open = OpenTab::of(opening(&format!("{}one", site())));
    let page = made(&client.done(&Request::open_tab(work, None, &open)));
    says(&mut client, page, "empty");
    let had = maker(home.child.id()).ok_or("nobody makes pages")?;
    home.end(libc::SIGTERM)?;
    lose(had);

    home.child = Home::start(&home.home)?;
    let mut client = Client::new(&home.socket());
    client.watch(work);
    says(&mut client, page, "empty");
    client.until("it runs", |client| {
        state(client, page) == Some(RunState::Running)
    });
    Ok(())
}
