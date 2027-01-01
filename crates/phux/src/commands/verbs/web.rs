//! `phux web`: the door is in `phux_pairing`, and the page that it gives out is
//! carried here. `PHUX_WEB_PAGE` names a directory with another.

use phux_pairing::commands::web::{self, Page, Web};

use super::{Done, Server};
use crate::commands::WebArgs;
use crate::commands::carried::Carried;

#[cfg(web_page)]
static CARRIED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/web_page"));
#[cfg(not(web_page))]
static CARRIED: &[u8] = &[];

pub(super) async fn run(server: Server, args: WebArgs) -> Done {
    let named = std::env::var_os("PHUX_WEB_PAGE").filter(|path| !path.is_empty());
    let page = named.map_or_else(
        || {
            let carried = Carried::read(std::hint::black_box(CARRIED));
            Page::packed(carried.map_or(&[][..], |carried| carried.bytes))
        },
        |path| Page::named(path.into()),
    );
    let door = Web {
        socket: server.socket.clone(),
        asker: server.link.asker().clone(),
        page,
        session: args.session,
        port: args.port,
        opens: !args.no_open,
    };
    // It makes connections of its own.
    drop(server);
    web::run(door).await
}
