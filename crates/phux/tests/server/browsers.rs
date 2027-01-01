//! Somebody who is invited to one block and has only a browser.

use std::error::Error;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use bytes::BytesMut;
use futures_util::{SinkExt as _, StreamExt as _};
use phux_chat::{ADD, MEMBER, Member, REMOVE};
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_dial::tls::{CertTrust, client_config};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Hello, Target};
use phux_protocol::wire::frame::ErrorCode;
use phux_protocol::wire::framing::split_frame;
use phux_resource::creator::{TELL, TELL_FORMAT, Tell, WhenBusy};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::header::{ORIGIN, SEC_WEBSOCKET_PROTOCOL};
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::client::{Client, rand_bytes, same};
use crate::guests::{Host, Tested};
use crate::server::{built, until};

/// One tab of a browser. It has no certificate, and can send no header but
/// the protocols that it speaks.
struct Tab(String);

impl Tab {
    /// With a secret of its own.
    fn new() -> Self {
        let half = || u128::from_be_bytes(rand_bytes());
        Self(format!("{:032x}{:032x}", half(), half()))
    }

    /// Come by the ticket of a link.
    fn opens(&self, host: &Host, ticket: &str) -> Tested<Client> {
        dials(
            &host.web,
            &format!("phux.v1, phux.ticket.{ticket}, phux.bearer.{}", self.0),
        )
    }

    /// Come as after a reload, which has only the secret.
    fn comes_back(&self, host: &Host) -> Tested<Client> {
        dials(&host.web, &format!("phux.v1, phux.bearer.{}", self.0))
    }
}

/// Come as a browser does, which says all that it has in `protocols`.
pub fn dials(at: &str, protocols: &str) -> Tested<Client> {
    let at = at.to_owned();
    let mut request = format!("wss://{at}/").into_client_request()?;
    let protocols = protocols.parse()?;
    request
        .headers_mut()
        .insert(SEC_WEBSOCKET_PROTOCOL, protocols);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let ws = runtime.block_on(async {
        let mut trust = client_config(&CertTrust::SkipVerify, None)?;
        trust.alpn_protocols = vec![b"http/1.1".to_vec()];
        let name = ServerName::try_from("localhost")?;
        let tcp = TcpStream::connect(&at).await?;
        let tls = TlsConnector::from(Arc::new(trust))
            .connect(name, tcp)
            .await?;
        Ok::<_, Box<dyn Error>>(client_async(request, tls).await?.0)
    })?;
    carried(runtime, ws)
}

/// Come as the page of `phux web` does, to its door at `host`.
pub fn opens(host: &str, token: &str) -> Tested<Client> {
    let mut request = format!("ws://{host}/ws").into_client_request()?;
    let headers = request.headers_mut();
    headers.insert(
        SEC_WEBSOCKET_PROTOCOL,
        format!("phux.v1, phux.bearer.{token}").parse()?,
    );
    headers.insert(ORIGIN, format!("http://{host}").parse()?);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let ws = runtime.block_on(async {
        let tcp = TcpStream::connect(host).await?;
        Ok::<_, Box<dyn Error>>(client_async(request, tcp).await?.0)
    })?;
    carried(runtime, ws)
}

/// What `ws` carries, for a client.
fn carried<S>(runtime: Runtime, ws: WebSocketStream<S>) -> Tested<Client>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (ours, theirs) = UnixStream::pair()?;
    theirs.set_nonblocking(true)?;
    std::thread::spawn(move || {
        runtime
            .block_on(async {
                let theirs = tokio::net::UnixStream::from_std(theirs)?;
                let (mut reads, mut writes) = theirs.into_split();
                let (mut to, mut from) = ws.split();
                let up = async {
                    let mut bytes = BytesMut::new();
                    while reads.read_buf(&mut bytes).await? > 0 {
                        while let Some(frame) = split_frame(&mut bytes)? {
                            to.send(Message::Binary(frame.freeze())).await?;
                        }
                    }
                    Ok::<_, Box<dyn Error>>(())
                };
                let down = async {
                    while let Some(Ok(message)) = from.next().await {
                        if let Message::Binary(bytes) = message {
                            writes.write_all(&bytes).await?;
                        }
                    }
                    Ok::<_, Box<dyn Error>>(())
                };
                tokio::select! { ended = up => ended, ended = down => ended }
            })
            .map_err(|why| why.to_string())
    });
    Ok(Client::over(ours))
}

/// The one block that a guest sees.
fn only_block(client: &mut Client) -> BlockKey {
    let sessions = client.host_view().sessions;
    assert_eq!(sessions.len(), 1, "nothing else is there");
    client.watch(same(&sessions[0].session.key));
    let blocks = client.session_view().blocks;
    assert_eq!(blocks.len(), 1, "nothing else is there");
    same(&blocks[0].block.key)
}

/// The ticket of a link, and the id of the guest.
fn invited(host: &Host, args: &[&str]) -> Tested<(String, String)> {
    let made = host.asks_for_a_link(args);
    let link = made["link"].as_str().ok_or("no link")?;
    let (open, ticket) = link.split_once("#ticket=").ok_or("no ticket")?;
    assert_eq!(open, "https://link.phux.computer/?url=wss://box.test:7443");
    let id = made["guest_id"].as_str().ok_or("no id")?;
    Ok((ticket.to_owned(), id.to_owned()))
}

/// Use a method of the block, or why not.
fn uses(
    client: &mut Client,
    block: BlockKey,
    method: &str,
    args: wire::Opaque,
) -> Result<(), wire::server::Failed> {
    let to = Target::Block(wire::BlockRef {
        host: same(&client.host),
        block: same(&block),
    });
    let operation = OperationId::from_bytes(rand_bytes());
    client.call(to, method, args, operation, false).map(drop)
}

/// Say it to the block, or why not.
fn says(client: &mut Client, chat: BlockKey, text: &str) -> Result<(), wire::server::Failed> {
    let tell = Tell {
        text: text.to_owned(),
        when_busy: WhenBusy::default(),
    };
    let args = serde_json::to_vec(&tell).unwrap_or_default();
    uses(client, chat, TELL, wire::Opaque::new(TELL_FORMAT, args))
}

fn said(host: &Host) -> Tested<Vec<(String, String)>> {
    let read = host.here.phux(&["chat", "read", "talk", "--json"])?.json();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let lines = read["lines"].as_array().ok_or("no lines")?.iter();
    Ok(lines
        .map(|line| (text(&line["by"]), text(&line["said"])))
        .filter(|(_, said)| !said.is_empty())
        .collect())
}

/// Two browsers and the owner write to each other, by their names.
#[test]
fn two_browsers_and_the_owner_chat() -> Tested {
    let host = Host::new()?;
    host.here.does(&["chat", "new", "talk"])?;
    let invites = |name: &str| {
        let args = [
            "chat",
            "invite",
            "talk",
            name,
            "--browser",
            "--host",
            "box.test:7443",
            "--json",
        ];
        invited(&host, &args)
    };
    let (ticket, ana_id) = invites("Ana")?;
    let (other, _) = invites("Bo")?;
    let (ana, bo) = (Tab::new(), Tab::new());
    let mut first = ana.opens(&host, &ticket)?;
    first.greet(Hello::new("a browser"));
    let talk = only_block(&mut first);
    let mut second = bo.opens(&host, &other)?;
    second.greet(Hello::new("a browser"));
    assert!(
        Tab::new().opens(&host, &ticket).is_err(),
        "a link works once"
    );
    assert!(Tab::new().comes_back(&host).is_err());

    assert_eq!(says(&mut first, talk, "hello"), Ok(()));
    assert_eq!(says(&mut second, talk, "hi Ana"), Ok(()));
    for method in [ADD, REMOVE] {
        let agent = Member {
            block: talk,
            at: "@1".to_owned(),
        };
        let args = wire::Opaque::new(MEMBER, serde_json::to_vec(&agent)?);
        let no = uses(&mut first, talk, method, args).err();
        let no = no.ok_or("a guest changed who is in the chat")?;
        assert_eq!(no.code, ErrorCode::PermissionDenied, "{method}: {no:?}");
    }
    host.here.does(&["chat", "send", "talk", "-m", "welcome"])?;
    let mut again = ana.comes_back(&host)?;
    again.greet(Hello::new("a browser"));
    assert_eq!(says(&mut again, talk, "I am back"), Ok(()));
    let all = said(&host)?;
    let of = |n: usize| (all[n].0.as_str(), all[n].1.as_str());
    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(of(0), ("Ana (guest)", "hello"));
    assert_eq!(of(1), ("Bo (guest)", "hi Ana"));
    assert_eq!(all[2].1, "welcome");
    assert_eq!(of(3), ("Ana (guest)", "I am back"));

    // Both tabs of one guest end together, and nobody else's.
    host.here.does(&["pair", "revoke", &ana_id])?;
    for tab in [&mut first, &mut again] {
        until("the end of the tab", || tab.is_over().then_some(()));
    }
    assert!(ana.comes_back(&host).is_err());
    assert_eq!(says(&mut second, talk, "still here"), Ok(()));

    // What opens a door is in no file, and nothing says it.
    let state = host.here.home.path();
    for secret in [&ticket, &other, &ana.0, &bo.0] {
        let mut look = std::process::Command::new("grep");
        let found = look.args(["-rlF", secret]).arg(state).output()?;
        assert!(found.stdout.is_empty(), "{found:?}");
    }
    Ok(())
}

/// Typing into a program is running commands, which a person has to allow.
#[test]
fn a_link_that_runs_commands_is_asked_about() -> Tested {
    let host = Host::new()?;
    let asks = ["pair", "--only", "plan", "--may", "type", "--browser"];
    let to = ["--host", "box.test:7443", "--json"];
    let plain = [&asks[..], &to].concat();
    let (looks, _) = invited(&host, &[&asks[..3], &["--browser"], &to[..]].concat())?;
    let no = host.here.phux(&plain)?;
    assert_ne!(no.code, Some(0), "{no:?}");
    let all = format!("{}{}", no.out, no.err);
    assert!(all.contains("runs commands there as you"), "{no:?}");
    let sure = [&plain[..], &["--yes"]].concat();
    let (types, _) = invited(&host, &sure)?;
    let long = [&sure[..], &["--expires", "25h"]].concat();
    assert_ne!(host.here.phux(&long)?.code, Some(0), "a day at most");

    let mut one = Tab::new().opens(&host, &looks)?;
    one.greet(Hello::new("a browser"));
    let mut two = Tab::new().opens(&host, &types)?;
    two.greet(Hello::new("a browser"));
    let block = only_block(&mut two);
    let view = two.open_view(block, Some((80, 24)));
    two.type_in(view, "echo from-$((40+2))\r");
    two.shows(view, "from-42");
    let block = only_block(&mut one);
    let view = one.open_view(block, None);
    one.shows(view, "from-42");
    one.type_in(view, "echo no-way\r");
    one.until("a refusal", |client| !client.refused.is_empty());

    // Whoever is in a pane has the owner's socket, and can't say yes for them.
    let line = format!(
        "{} {} 2>&1 | tr -d '\\n'",
        built("phux").display(),
        sure.join(" ")
    );
    host.here.does(&["send-keys", "@1", &line, "Enter"])?;
    until("a refusal", || {
        let seen = host.here.phux(&["snapshot", "@1"]).ok()?.out;
        let seen: String = seen.split_whitespace().collect();
        seen.contains("onlyapersonmaysayso").then_some(())
    });
    let seen = host.here.phux(&["snapshot", "@1"])?.out;
    assert!(!seen.contains("no-way"), "{seen}");
    Ok(())
}
