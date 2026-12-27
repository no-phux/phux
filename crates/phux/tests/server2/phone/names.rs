//! What a phone changes from its menus: a pane is split, and things get new
//! names.

use phux_client::blocks::terminal;
use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, PlaceAt, Side};
use phux_core::resource::TerminalLaunch;

use super::{Became, Once, Paired, Phone, SessionKey, Tested, same, wire};

impl Phone {
    /// Ask for it, and say what the server did.
    pub(super) fn changes(&mut self, request: Request) -> wire::Applied {
        let asked = self.computer.once(Once::Change(request));
        self.hears("what became of it", |news| match news {
            super::News::Became { operation, how } if *operation == asked => match how {
                Became::Done(Some(applied)) => Some((**applied).clone()),
                how => panic!("{how:?}"),
            },
            _ => None,
        })
    }

    /// The names of the session, of each tab and of each block.
    fn names(&self, session: SessionKey) -> Option<Vec<String>> {
        self.computer.records(|records| {
            let mut lines = records.host()?.sessions().into_iter();
            let line = lines.find(|line| line.session.key == session)?;
            let view = records.session(session)?;
            let tabs = view.tabs().filter_map(|tab| tab.name.clone());
            let blocks = view.blocks().filter_map(|block| block.name.clone());
            let own = std::iter::once(line.session.name.clone());
            Some(own.chain(tabs).chain(blocks).collect())
        })
    }
}

#[test]
fn a_pane_is_split_and_everything_gets_a_new_name() -> Tested {
    let paired = Paired::new()?;
    let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
    let session = phone.shows();
    let block: BlockKey = same(&phone.opens(session)?.block.block)?;
    let shell = terminal(TerminalLaunch::default())?;
    let (side, share) = (Side::Below, None);
    let at = PlaceAt::Beside { block, side, share };
    let applied = phone.changes(Request::open(&shell, at, None));
    // By these the app finds its way to the new one.
    assert_eq!(applied.blocks.len(), 1);
    let place = applied
        .session
        .or_else(|| Some(applied.views.first()?.session));
    assert_eq!(place, Some(same(&session)?));

    let tab = phone.until("both in one tab", |phone| {
        phone.computer.records(|records| {
            let view = records.session(session)?;
            let tab = view.tabs().next()?;
            (tab.blocks().count() == 2).then_some(tab.key)
        })
    });
    phone.changes(Request::rename_block(block, Some("server".to_owned())));
    phone.changes(Request::rename_tab(tab, Some("logs".to_owned())));
    phone.changes(Request::rename_session(session, "ship it".to_owned()));
    let names = ["ship it", "logs", "server"];
    phone.until("the new names", |phone| {
        (phone.names(session)? == names).then_some(())
    });
    paired.here.stops()?;
    let mut server = paired.server;
    server.wait()?;
    Ok(())
}
