//! Who uses the server all the while: a person at a terminal, one with a phone,
//! and one who looks at a web page.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, CloseTarget};
use phux_protocol::v2::client::ViewClose;
use serde_json::json;

use super::{AGENT, FULL, Tested};
use crate::client::Client;
use crate::common::PtyAttach;
use crate::life::{made, session};
use crate::line::Computer;
use crate::page::ends::{children, maker};
use crate::page::moves::seen;
use crate::page::{chrome, look, opening, pixels, site};
use crate::person::configure;
use crate::phone::{PHONE, Paired, Phone};
use crate::server::{SOON, built, until};

/// Leaves the terminal client.
const DETACH: &[u8] = b"\x01d";

pub struct Company {
    paired: Paired,
    /// What serves. The clients of `paired.here` may be another version.
    serves: PathBuf,
    /// Stays the whole time.
    person: PtyAttach,
    /// The terminal client that the person began with.
    draws: u32,
    phone: Phone,
    session: SessionKey,
    /// The session with the page that stays.
    pages: SessionKey,
    page: BlockKey,
}

/// The phux that a variable names, or this one.
fn program(named: &str) -> PathBuf {
    let named = std::env::var_os(named).filter(|path| !path.is_empty());
    named.unwrap_or_else(|| built("phux")).into()
}

/// Nothing else shows it. It is one character, as a word may come back, and be
/// drawn, in two parts.
fn sign(turn: u32) -> String {
    char::from_u32(0x4e00 + turn).map_or_default(String::from)
}

/// The program that draws, which `phux attach` starts again if it crashes.
fn drawing(person: &PtyAttach) -> u32 {
    until("a terminal client", || {
        let of = children(person.pid());
        of.first().map(|(pid, _)| *pid)
    })
}

fn opens_page(client: &mut Client, pages: SessionKey) -> BlockKey {
    let moves = OpenTab::of(opening(&format!("{}moves", site())));
    made(&client.done(&Request::open_tab(pages, None, &moves)))
}

impl Company {
    pub fn new() -> Tested<Self> {
        let serves = program("SOAK_SERVER");
        let here = Computer::with(serves.clone())?;
        let browser = json!(chrome());
        let config = format!("[defaults]\nshell = \"/bin/sh\"\nbrowser = {browser}\n");
        configure(here.home.path(), &config)?;
        let mut paired = Paired::on(here, Computer::socket, |_| Ok(PHONE.to_owned()))?;
        paired.here.program = program("SOAK_CLIENTS");
        let here = &paired.here;

        let new = ["new", "--json", "-s", "desk", "--", "/bin/sh", "-c", FULL];
        let desk = format!("@{}", here.phux(&new)?.json()["terminal_id"]);
        // While it is the only one, it is what the person types into.
        let person = here.at_a_terminal("attach", &["desk"]);
        person.await_painted(&["ready"], SOON);
        for split in ["vertical", "horizontal"] {
            let beside = ["spawn", "--target", &desk, "--split", split];
            here.does(&[&beside[..], &["--", "/bin/sh", "-c", AGENT]].concat())?;
        }
        let draws = drawing(&person);

        let mut phone = Phone::new(paired.target(&format!("quic://{}", paired.quic))?)?;
        let work = phone.shows();
        phone.is_back();

        let mut client = Client::new(&here.socket());
        let pages = session(&mut client, "pages");
        let page = opens_page(&mut client, pages);
        Ok(Self {
            paired,
            serves,
            person,
            draws,
            phone,
            session: work,
            pages,
            page,
        })
    }

    pub const fn here(&self) -> &Computer {
        &self.paired.here
    }

    pub fn server(&self) -> u32 {
        self.paired.server.id()
    }

    /// The program that has the pages.
    pub fn pages(&self) -> Tested<u32> {
        Ok(maker(self.server()).ok_or("nobody has the pages")?)
    }

    /// The terminal client, which is still the one that the person began with.
    pub fn draws(&self) -> u32 {
        assert_eq!(drawing(&self.person), self.draws, "it crashed");
        self.draws
    }

    /// How long until the person sees what they type. Somebody else comes, sees
    /// it too and goes.
    pub fn at_the_terminal(&mut self, turn: u32) -> Duration {
        let sign = sign(turn);
        self.person.forget();
        let typed = Instant::now();
        self.person.send(sign.as_bytes());
        self.person.await_painted(&[&sign], SOON);
        let took = typed.elapsed();

        let mut other = self.here().at_a_terminal("attach", &["desk"]);
        other.await_painted(&[&sign], SOON);
        other.send(DETACH);
        assert!(other.wait_exit(SOON).success());
        assert!(other.terminal_is_cooked());
        took
    }

    /// Only the phone does something until then: it listens.
    pub fn rests(&mut self, end: Instant) {
        self.phone.listens(end);
    }

    /// How long until the phone hears that what it typed went in.
    pub fn on_the_phone(&mut self) -> Tested<Duration> {
        let block = self.phone.opens(self.session)?;
        let typed = Instant::now();
        // Each key leaves a receipt, so there are few.
        let keys = self.phone.types(block, ":");
        self.phone.are_done(keys);
        let took = typed.elapsed();
        self.phone.leaves(block);
        self.phone.news.clear();
        Ok(took)
    }

    /// How much longer a key takes until it is seen in a picture of the page
    /// that is there all the while, than of one that was just opened. The
    /// browser draws without a graphics card, so either takes twice as long
    /// when the computer has other work. And how long it takes on the new one.
    pub fn on_the_page(&self) -> [Duration; 2] {
        let mut client = Client::new(&self.here().socket());
        let new = opens_page(&mut client, self.pages);
        let [old, just_opened] = [self.page, new].map(|page| {
            let view = look(&mut client, page, "image/jpeg", pixels(1280, 800, 100));
            let took = seen(&mut client, view);
            client.send(ViewClose { stream: view });
            client.until("the end", |client| client.views[&view].end.is_some());
            took
        });
        client.done(&Request::close(CloseTarget::Block(new), 0));
        [old.saturating_sub(just_opened), just_opened]
    }

    pub fn upgrade(&mut self) -> Tested {
        let here = &mut self.paired.here;
        let clients = std::mem::replace(&mut here.program, self.serves.clone());
        here.does(&["upgrade"])?;
        here.program = clients;
        self.phone.is_back();
        Ok(())
    }

    pub fn ends(mut self) -> Tested {
        self.person.send(DETACH);
        assert!(self.person.wait_exit(SOON).success());
        self.paired.here.stops()?;
        assert!(self.paired.server.wait()?.success());
        Ok(())
    }
}
