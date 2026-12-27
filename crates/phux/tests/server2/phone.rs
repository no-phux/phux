//! What a phone has of a computer that it is paired with, over the network it
//! is on.

mod between;
mod leads;
mod record;

use std::error::Error;
use std::io;
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use phux_client::blocks::{self, Became, News, Once, State, Tries, same};
use phux_client_core::blocks::Ask;
use phux_client_runtime::Target;
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::{Act, ViewOpen};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::TYPED;
use phux_protocol::v2::{self as wire, OperationId, Reply};
use serde_json::Value;

use crate::line::Computer;
use crate::paired;
use crate::server::{SOON, until};
use between::Between;

type Tested = Result<(), Box<dyn Error>>;

/// What `phux pair` lets a phone do.
const PHONE: &str = phux_server::workload::PAIRED_DEVICE_SCOPE;

/// A computer that a phone is paired with, and how it is dialed.
struct Paired {
    here: Computer,
    quic: SocketAddr,
    web: SocketAddr,
    /// The lines of its entry in the phone's config, but for the address.
    trust: String,
    /// Of its certificate.
    pin: String,
    device: String,
    server: Child,
}

/// Start its server, of 1.x or of 2.0.
fn serves(here: &Computer, at: &Path, quic: SocketAddr, web: SocketAddr) -> io::Result<Child> {
    here.command(&["server", "--session", "work"])
        .args(["--quic", &quic.to_string(), "--listen", &web.to_string()])
        .env("PHUX_WS_SECURE", "1")
        .env("PHUX_SOCKET", at)
        .env("PHUX_SSH", here.home.path().join("ssh"))
        .spawn()
}

impl Computer {
    /// Wait until its programs were given that, and nothing else.
    fn has(&self, all: &str) {
        until(all, || {
            let read = std::fs::read_to_string(self.home.path().join("got")).ok()?;
            assert!(all.starts_with(&read), "{read:?} is not of {all:?}");
            (read == all).then_some(())
        });
    }
}

/// Pair a device, as `phux pair` does it for a person. Its name there, and the
/// lines of its config.
fn lets_in(here: &Computer, name: &str, scope: &str, pin: &str) -> (String, String) {
    let home = here.home.path();
    let enrolled = paired::enroll(home, name, &[scope], |args, stdin| {
        let is_key = args.contains(&"add-key");
        let human: &[&str] = if is_key {
            &["--principal", "human"]
        } else {
            &[]
        };
        paired::output_with_stdin(here.command(&[args, human].concat()), stdin)
    });
    let trust = format!(
        "token-file = \"{}\"\ncert-fingerprint = \"{pin}\"\n{}",
        home.join("token").display(),
        enrolled.remote_lines()
    );
    (enrolled.credential_id, trust)
}

impl Paired {
    fn new() -> Result<Self, Box<dyn Error>> {
        Self::at(Computer::socket, |_| Ok(PHONE.to_owned()))
    }

    fn at(
        socket: fn(&Computer) -> PathBuf,
        scope: fn(&Computer) -> Result<String, Box<dyn Error>>,
    ) -> Result<Self, Box<dyn Error>> {
        let here = Computer::new()?;
        let home = here.home.path();
        paired::write_paired_policy(&home.join(".config/phux/config.toml"));
        here.does(&["workload", "authority", "--init"])?;
        let quic = UdpSocket::bind("127.0.0.1:0")?.local_addr()?;
        let web = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let at = socket(&here);
        std::fs::create_dir_all(at.parent().ok_or("no folder")?)?;
        let server = serves(&here, &at, quic, web)?;
        let pair: Value = until("a door to pair with", || {
            let mut pair = here.command(&["pair", "--json"]);
            let said = pair.env("PHUX_SOCKET", &at).output().ok()?;
            serde_json::from_slice(&said.stdout).ok()
        });
        let text = |key: &str| pair[key].as_str().ok_or("not said");
        std::fs::write(home.join("token"), text("token")?)?;
        let pin = text("cert_fingerprint")?.to_owned();
        let (device, trust) = lets_in(&here, "phone", &scope(&here)?, &pin);
        Ok(Self {
            here,
            quic,
            web,
            trust,
            pin,
            device,
            server,
        })
    }

    /// What the phone kept when it was paired, for this address.
    fn target(&self, endpoint: &str) -> Result<Target, Box<dyn Error>> {
        let config = self.here.home.path().join("phone.toml");
        let entry = format!(
            "[[remote]]\nname = \"box\"\nendpoint = \"{endpoint}\"\n{}",
            self.trust
        );
        std::fs::write(&config, entry)?;
        Ok(Target::resolve("box", Some(&config))?)
    }
}

/// A phone that shows a session.
struct Phone {
    computer: blocks::Computer,
    wakes: Receiver<()>,
    /// What came and nobody asked for yet.
    news: Vec<News>,
}

impl Phone {
    fn new(target: Target) -> Result<Self, Box<dyn Error>> {
        let (wakes, waits) = channel();
        let wake = move || wakes.send(()).unwrap_or_default();
        let tries = Tries {
            quiet: Duration::from_secs(1),
            answers: Duration::from_millis(700),
            ..Tries::default()
        };
        Ok(Self {
            computer: blocks::Computer::open(target, "phone", tries, Arc::new(wake))?,
            wakes: waits,
            news: Vec::new(),
        })
    }

    /// Wait until something is so.
    fn until<T>(&mut self, what: &str, mut is: impl FnMut(&mut Self) -> Option<T>) -> T {
        loop {
            self.news.extend(self.computer.news());
            if let Some(found) = is(self) {
                return found;
            }
            let woken = self.wakes.recv_timeout(SOON);
            assert!(woken.is_ok(), "never: {what}; {:?}", self.computer.state());
        }
    }

    /// Take the first of the news that is it.
    fn hears<T>(&mut self, what: &str, is: impl Fn(&News) -> Option<T>) -> T {
        self.until(what, |phone| {
            let at = phone.news.iter().position(|news| is(news).is_some())?;
            is(&phone.news.remove(at))
        })
    }

    /// What the host answers to a read.
    fn reads<T: serde::de::DeserializeOwned>(&mut self, method: &str) -> serde_json::Result<T> {
        let ask = wire::Opaque::new(JSON, "{}");
        let asked = self.computer.read(wire::Target::Host, method, ask);
        let bytes = self.hears(method, |news| match news {
            News::Said(said) => match &**said {
                ToClient::BlockResult(answer) if Some(answer.request_id) == asked => {
                    Some(answer.result.bytes.to_vec())
                }
                ToClient::Failed(why) => panic!("{why:?}"),
                _ => None,
            },
            _ => None,
        });
        serde_json::from_slice(&bytes)
    }

    fn is(&mut self, what: &str, is: impl Fn(&State) -> bool) -> State {
        self.until(what, |phone| Some(phone.computer.state()).filter(&is))
    }

    /// The session "work", once its records are here.
    fn shows(&mut self) -> SessionKey {
        let session = self.until("the list", |phone| {
            phone.computer.records(|records| {
                let mut all = records.host()?.sessions().into_iter();
                Some(all.find(|line| line.session.name == "work")?.session.key)
            })
        });
        self.computer.show(Some(session));
        self.until("the session", |phone| {
            phone.computer.records(|records| {
                records.session(session)?.blocks().next()?;
                Some(session)
            })
        })
    }

    /// Open the only block, and say where what is typed goes.
    fn opens(&mut self, session: SessionKey) -> Result<Block, Box<dyn Error>> {
        let key = self.computer.records(|records| {
            let view = records.session(session)?;
            Some(view.blocks().next()?.key)
        });
        self.opens_block(key.ok_or("no block")?)
    }

    fn opens_block(&mut self, key: BlockKey) -> Result<Block, Box<dyn Error>> {
        let State::Here(welcome) = self.is("it", |state| matches!(state, State::Here(_))) else {
            return Err("it is not here".into());
        };
        let block = wire::BlockRef {
            host: welcome.host,
            block: same(&key)?,
        };
        let request_id = self.computer.number();
        let open = ViewOpen {
            request_id,
            caller: None,
            block,
            output: "screen".to_owned(),
            formats: vec!["terminal.vt/1".to_owned()],
            size: None,
            after_log: None,
            after_run: None,
            after: None,
            only_looks: Some(true),
            scale: None,
            gives_way: None,
            up: None,
            answers: None,
            asked_by: None,
        };
        assert!(self.computer.say(open));
        let run = self.hears("the view", |news| match news {
            News::Said(said) => match &**said {
                ToClient::ViewOpened(view) if view.request_id == request_id => Some(view.run),
                _ => None,
            },
            _ => None,
        });
        Ok(Block { block, run })
    }

    /// Each key by itself, as a hand does it.
    fn types(&self, to: Block, line: &str) -> Vec<OperationId> {
        let keys = line.bytes().chain(*b"\r").map(|key| {
            self.computer.once(Once::Input {
                block: to.block,
                run: to.run,
                act: Act::Typed,
                input: wire::Opaque::new(TYPED, vec![key]),
            })
        });
        keys.collect()
    }

    /// Nothing else became of any of them.
    fn are_done(&mut self, all: Vec<OperationId>) {
        for one in all {
            let how = self.hears("what became of it", |news| match news {
                News::Became { operation, how } if *operation == one => Some(match how {
                    Became::Done(_) => String::new(),
                    how => format!("{how:?}"),
                }),
                _ => None,
            });
            assert_eq!(how, "");
        }
    }

    /// The question of a block, and which block that is.
    fn is_asked(&mut self, session: SessionKey) -> (BlockKey, Ask) {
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

    fn is_back(&mut self) {
        self.hears("it again", |news| matches!(news, News::Here).then_some(()));
    }
}

#[derive(Debug, Clone, Copy)]
struct Block {
    block: wire::BlockRef,
    run: wire::RunId,
}

/// Whatever breaks, each key goes in once, and in order.
fn types_through(mut paired: Paired, target: Target, between: &Between) -> Tested {
    let mut phone = Phone::new(target)?;
    let session = phone.shows();
    phone.is_back();
    let block = phone.opens(session)?;
    let keys = phone.types(block, "echo 0 >>got");
    phone.are_done(keys);
    paired.here.has("0\n");

    // It arrives, and the phone never hears so.
    between.loses_answers();
    let keys = phone.types(block, "echo 1 >>got");
    paired.here.has("0\n1\n");
    between.changes();
    phone.computer.look();
    let more = phone.types(block, "echo 2 >>got");
    phone.is_back();
    phone.are_done(keys);
    phone.are_done(more);
    paired.here.has("0\n1\n2\n");

    // It does not arrive.
    between.loses_questions();
    let keys = phone.types(block, "echo 3 >>got");
    phone.is("a break", |state| !matches!(state, State::Here(_)));
    paired.here.has("0\n1\n2\n");
    between.changes();
    phone.computer.moved();
    phone.is_back();
    phone.are_done(keys);
    paired.here.has("0\n1\n2\n3\n");

    // The views are to be opened again, and the records go on.
    let block = phone.opens(session)?;
    between.loses_answers();
    let keys = phone.types(block, "echo 4 >>got");
    paired.here.has("0\n1\n2\n3\n4\n");
    paired.here.does(&["upgrade", "--json"])?;
    between.changes();
    phone.computer.look();
    phone.is_back();
    phone.are_done(keys);
    paired.here.does(&["new", "--json", "-s", "other"])?;
    phone.until("the new session", |phone| {
        let count = |records: &blocks::Records| Some(records.host()?.sessions().len());
        (phone.computer.records(count) == Some(3)).then_some(())
    });

    // What a person types last still goes.
    phone.types(block, "echo 5 >>got");
    drop(phone);
    paired.here.has("0\n1\n2\n3\n4\n5\n");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

#[test]
fn over_quic_each_key_goes_in_once_whatever_breaks() -> Tested {
    let paired = Paired::new()?;
    let between = Between::udp(paired.quic)?;
    let target = paired.target(&format!("quic://{}", between.at))?;
    types_through(paired, target, &between)
}

#[test]
fn over_websocket_each_key_goes_in_once_whatever_breaks() -> Tested {
    let paired = Paired::new()?;
    let between = Between::tcp(paired.web)?;
    let target = paired.target(&format!("wss://{}", between.at))?;
    types_through(paired, target, &between)
}

/// It is no break if a picture takes long to go up.
#[test]
fn what_takes_long_to_go_up_goes_up_once() -> Tested {
    const LONG: usize = 128 * 1024;
    let mut paired = Paired::new()?;
    let between = Between::tcp(paired.web)?;
    let mut phone = Phone::new(paired.target(&format!("wss://{}", between.at))?)?;
    let session = phone.shows();
    phone.is_back();
    let block = phone.opens(session)?;
    let line = format!("stty raw -echo; printf 1 >got; head -c {LONG} | wc -c >>got");
    let keys = phone.types(block, &line);
    phone.are_done(keys);
    paired.here.has("1");
    between.is_slow(Duration::from_millis(500));
    let long = phone.computer.once(Once::Input {
        block: block.block,
        run: block.run,
        act: Act::Pasted,
        input: wire::Opaque::new(TYPED, vec![b'x'; LONG]),
    });
    phone.computer.look();
    phone.are_done(vec![long]);
    paired.here.has(&format!("1{LONG}\n"));
    let broke = |news: &News| matches!(news, News::Away | News::Here);
    assert!(!phone.news.iter().any(broke), "{:?}", phone.news);
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// It was paired before there was any 2.0, and nobody pairs it again.
#[test]
fn a_phone_finds_out_by_itself_that_its_computer_switched() -> Tested {
    let mut paired = Paired::at(Computer::old, |_| Ok(PHONE.to_owned()))?;
    let (old, new) = (paired.here.old(), paired.here.socket());
    let stops_old = |paired: &mut Paired| -> Tested {
        let mut stop = paired.here.command(&["server", "stop", "--yes"]);
        assert!(stop.env("PHUX_SOCKET", &old).status()?.success());
        paired.server.wait()?;
        Ok(())
    };
    for (scheme, at) in [("quic", paired.quic), ("wss", paired.web)] {
        let target = paired.target(&format!("{scheme}://{at}"))?;
        let mut phone = Phone::new(target)?;
        phone.is("a 1.x server", |state| *state == State::Old);
        let is_here = |phone: &Phone, beside: bool| {
            until("a 2.0 server", || {
                phone.computer.look();
                let state = phone.computer.state();
                matches!(state, State::Here(welcome) if welcome.old_too == beside).then_some(())
            });
        };
        // Both live there.
        let mut second = serves(&paired.here, &new, paired.quic, paired.web)?;
        is_here(&phone, true);
        phone.shows();
        paired.here.stops()?;
        second.wait()?;
        phone.is("1.x alone", |state| *state == State::Old);
        // Only the new one does.
        stops_old(&mut paired)?;
        paired.server = serves(&paired.here, &new, paired.quic, paired.web)?;
        is_here(&phone, false);
        phone.shows();
        drop(phone);
        // And back, for the other way to it.
        paired.here.stops()?;
        paired.server.wait()?;
        paired.server = serves(&paired.here, &old, paired.quic, paired.web)?;
        until("a 1.x server", || UnixStream::connect(&old).ok());
    }
    stops_old(&mut paired)
}

/// Start an agent that asks something, then writes down what it is told.
fn an_agent_asks(here: &Computer) -> Tested {
    let agent = here.home.path().join("claude");
    std::fs::copy("/bin/sh", &agent)?;
    let agent = agent.to_str().ok_or("not text")?;
    let script = "stty -icanon; printf '\\033]2;phux-ask[go]:Go on\\033\\\\'; read go; \
                  printf '\\033]2;done\\033\\\\'; echo \"go $go\" >>got; \
                  while read line; do echo \"$line\" >>got; done";
    here.does(&["spawn", "--session", "work", "--", agent, "-c", script])
}

fn answers(phone: &Phone, block: Block, asked: &Ask) -> Result<OperationId, Box<dyn Error>> {
    Ok(phone.computer.once(Once::Answer {
        block: block.block,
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

/// It is not the person whom the agent asks.
#[test]
fn a_guest_types_in_its_session_alone_and_does_not_answer() -> Tested {
    let mut paired = Paired::at(Computer::socket, |here| {
        here.does(&["new", "--json", "-s", "other"])?;
        let all = here.phux(&["ls", "--json"])?.json();
        let mut all = all["sessions"].as_array().ok_or("no list")?.iter();
        let work = all.find(|one| one["name"] == "work").ok_or("no work")?;
        let key = work["key"].as_str().ok_or("no key")?;
        Ok(format!("inventory,observe,input@session:{key}"))
    })?;
    an_agent_asks(&paired.here)?;
    let mut phone = Phone::new(paired.target(&format!("wss://{}", paired.web))?)?;
    let session = phone.shows();
    let seen = phone.computer.records(|records| {
        let all = records.host()?.sessions().into_iter();
        Some(
            all.map(|line| line.session.name.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(seen, Some(vec!["work".to_owned()]));

    let (key, asked) = phone.is_asked(session);
    let block = phone.opens_block(key)?;
    let answer = answers(&phone, block, &asked)?;
    let why = phone.hears("a refusal", |news| match news {
        News::Became { operation, how } if *operation == answer => Some(format!("{how:?}")),
        _ => None,
    });
    assert!(why.starts_with("NotTaken(\"only "), "{why}");
    let keys = phone.types(block, "a line");
    phone.are_done(keys);
    paired.here.has("go a line\n");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// It hears why, and does not go on trying.
#[test]
fn a_phone_that_is_removed_is_told_so() -> Tested {
    let mut paired = Paired::new()?;
    let target = paired.target(&format!("quic://{}", paired.quic))?;
    let mut phone = Phone::new(target)?;
    phone.is("it", |state| matches!(state, State::Here(_)));
    paired.here.does(&["workload", "revoke", &paired.device])?;
    let refused = phone.is("a refusal", |state| matches!(state, State::Refused(_)));
    let State::Refused(why) = refused else {
        return Err("not refused".into());
    };
    assert!(why.contains("pair"), "{why}");
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
