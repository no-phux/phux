//! Ports that a client reaches through the server, and the other way round.

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use bytes::Bytes;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_protocol::forward::{ForwardListener, ForwardSpec};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::BlockRead;
use phux_protocol::v2::forward::{
    ANNOUNCE, AT_ONCE, BYTES, CLOSE, LIST, LISTEN, MOST_BYTES, MOST_OPEN, NEXT, Named, News, OPEN,
    Piece, READ, STOP, WRITE, read_came, sent_bytes,
};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::wire::frame::ErrorCode;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::box_there::Any;
use crate::cli::{phux, phux_command};
use crate::client::{Client, rand_bytes};
use crate::life::{command, made, session};
use crate::person::configure;
use crate::read::read;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A `phux forward` that goes on, and is ended with the test.
struct Runs {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Runs {
    fn new(mut command: Command) -> Self {
        let command = command.stdin(Stdio::null()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (says, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                drop(says.send(line));
            }
        });
        Self { child, lines }
    }

    fn line(&self) -> String {
        self.lines.recv_timeout(crate::server::SOON).unwrap()
    }

    /// The port that it says next that something listens on.
    fn port(&self) -> u16 {
        let line = self.line();
        let at = line.strip_prefix("Forwarding ").unwrap();
        let at = at.split(' ').next().unwrap();
        at.rsplit(':').next().unwrap().parse().unwrap()
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// A port here that says back all that it hears, once that is over.
fn echoes() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            std::thread::spawn(move || {
                let mut heard = Vec::new();
                (&stream).read_to_end(&mut heard).unwrap();
                (&stream).write_all(&heard).unwrap();
            });
        }
    });
    port
}

/// What comes back. One that is refused fails, and may do so at any point.
fn says_back(port: u16, text: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(crate::server::SOON))?;
    stream.write_all(text)?;
    stream.shutdown(Shutdown::Write)?;
    let mut heard = Vec::new();
    stream.read_to_end(&mut heard)?;
    Ok(heard)
}

fn long_text() -> Vec<u8> {
    (0..3_000_000_u32).map(|at| (at % 251) as u8).collect()
}

#[test]
fn ports_are_forwarded_both_ways_to_a_linked_computer() {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    let echo = echoes();
    let (to, back) = (format!("0:localhost:{echo}"), format!("0:127.0.0.1:{echo}"));
    let args = ["forward", "-L", &to, "-R", &back, "--remote", "box"];
    let mut runs = Runs::new(near.command(&args));
    let text = long_text();
    let (here, there) = (runs.port(), runs.port());
    for port in [here, there] {
        assert!(
            says_back(port, &text).unwrap() == text,
            "it is not what was sent"
        );
    }

    let listed = || -> Value {
        serde_json::from_str(&near.does(&["forward", "ls", "--json", "--remote", "box"])).unwrap()
    };
    let all = listed();
    let all = all["listeners"].as_array().unwrap();
    let [local, remote] = &all[..] else {
        panic!("{all:?}");
    };
    let (local, remote) = if local["direction"] == "local" {
        (local, remote)
    } else {
        (remote, local)
    };
    assert_eq!(local["listen_port"], here);
    assert_eq!(remote["listen_port"], there);
    assert_eq!(remote["to_target"], text.len());
    assert_eq!(remote["from_target"], text.len());
    assert!(
        near.does(&["forward", "ls", "--remote", "box"])
            .contains("server 127.0.0.1")
    );

    // It ends once other clients have ended all that it listened for.
    for one in [local, remote] {
        let id = one["id"].to_string();
        near.does(&["forward", "close", &id, "--remote", "box"]);
    }
    let ended = until("it ends", || runs.child.try_wait().unwrap());
    assert!(ended.success());
    assert!(TcpStream::connect(("127.0.0.1", there)).is_err());
    assert_eq!(listed()["listeners"], json!([]));
}

/// A page is opened again after the server was replaced, on the same ports.
#[test]
fn ports_are_forwarded_again_once_the_server_is_back() {
    let mut server = Server::new();
    let echo = echoes();
    let (to, back) = (format!("0:localhost:{echo}"), format!("0:localhost:{echo}"));
    let mut command = phux_command(server.home.path(), &server.socket());
    let runs = Runs::new({
        command.args(["forward", "-L", &to, "-R", &back]);
        command
    });
    let ports = [runs.port(), runs.port()];
    for port in ports {
        assert_eq!(says_back(port, b"one").unwrap(), b"one");
    }
    server.restart();
    for port in ports {
        comes_back(port);
    }
}

fn comes_back(port: u16) {
    until("the port again", || {
        let heard = says_back(port, b"two").ok()?;
        (heard == b"two").then_some(())
    });
}

/// Nobody would hear that nothing comes through any more.
#[test]
fn a_forward_to_a_computer_that_lets_nobody_in_ends_and_says_why() -> Tested {
    let (near, far) = (Any::start(2), Any::start(2));
    near.adds(&far);
    let to = format!("0:localhost:{}", echoes());
    let mut command = near.command(&["forward", "--remote", "box", "-L", &to]);
    let mut runs = Runs::new({
        command.stderr(Stdio::piped());
        command
    });
    assert_eq!(says_back(runs.port(), b"one")?, b"one");
    let refuses = "#!/bin/sh\necho 'box: Permission denied (publickey).' >&2\nexit 255\n";
    std::fs::write(near.home().join("ssh"), refuses)?;
    drop(far);
    let code = until("its end", || runs.child.try_wait().ok()?);
    let mut said = String::new();
    let err = runs.child.stderr.as_mut().ok_or("no stderr")?;
    err.read_to_string(&mut said)?;
    assert_eq!(code.code(), Some(1), "{said}");
    assert!(said.contains("Permission denied (publickey)"), "{said}");
    Ok(())
}

/// It may be back at any time, so this goes on, and says each reason once.
#[test]
fn a_forward_that_waits_for_a_linked_computer_says_why() -> Tested {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    let to = format!("0:localhost:{}", echoes());
    let mut command = near.command(&["forward", "--remote", "box", "-L", &to]);
    let mut runs = Runs::new({
        command.stderr(Stdio::piped());
        command
    });
    assert_eq!(says_back(runs.port(), b"one")?, b"one");
    let err = BufReader::new(runs.child.stderr.take().ok_or("no stderr")?);
    let mut reasons = err.lines().map_while(Result::ok);
    let mut reasons = reasons.by_ref().filter(|line| line.contains("'box'"));
    drop(far);
    let first = reasons.next().ok_or("no reason")?;
    assert!(first.contains("trying again"), "{first}");
    let refuses = "#!/bin/sh\necho 'box: Permission denied (publickey).' >&2\nexit 255\n";
    std::fs::write(near.home().join("ssh"), refuses)?;
    let second = reasons.next().ok_or("no other reason")?;
    assert!(second.contains("Permission denied"), "{first}\n{second}");
    assert!(runs.child.try_wait()?.is_none(), "it goes on");
    Ok(())
}

/// The server may still hold it for the connection that was lost.
#[test]
fn a_port_there_that_is_held_is_asked_for_again() -> Tested {
    let mut server = Server::new();
    let to = format!("0:localhost:{}", echoes());
    let mut command = phux_command(server.home.path(), &server.socket());
    let runs = Runs::new({
        command.args(["forward", "-L", &to, "-R", &to]);
        command
    });
    let (here, there) = (runs.port(), runs.port());
    assert!(server.end().success());
    let holds = TcpListener::bind(("127.0.0.1", there))?;
    server.again();
    // By then the server was asked for the other.
    comes_back(here);
    drop(holds);
    comes_back(there);
    Ok(())
}

#[test]
fn a_pane_has_its_ports_forwarded() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let program = "import socket
s=socket.create_server(('127.0.0.1',0))
print('ready',flush=True)
while True:
  c,_=s.accept(); c.sendall(b'from the pane'); c.close()";
    let program = OpenTab::of(command(&["python3", "-c", program]));
    let block = made(&client.done(&Request::open_tab(session, None, &program)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    let mut command = phux_command(server.home.path(), &server.socket());
    command.args(["forward", "@1"]);
    let runs = Runs::new(command);
    let port = runs.port();
    assert_eq!(says_back(port, b"").unwrap(), b"from the pane");
}

fn call(client: &mut Client, method: &str, args: wire::Opaque) -> Result<Bytes, Failed> {
    let operation = OperationId::from_bytes(rand_bytes());
    match client.call(wire::Target::Host, method, args, operation, false)? {
        ToClient::BlockResult(answer) => Ok(answer.result.bytes),
        other => panic!("{other:?}"),
    }
}

fn does<T: DeserializeOwned>(client: &mut Client, method: &str, args: &Value) -> Result<T, Failed> {
    let said = call(client, method, wire::Opaque::new(JSON, args.to_string()))?;
    Ok(serde_json::from_slice(&said).unwrap())
}

fn opens(client: &mut Client, port: u16) -> Result<u64, Failed> {
    let to = json!({"tcp": {"host": "localhost", "port": port}});
    does(client, OPEN, &to)
}

fn sends(client: &mut Client, id: u64, at: u64, text: &'static [u8]) -> Result<Bytes, Failed> {
    let piece = Piece {
        at,
        is_last: false,
        bytes: Bytes::from_static(text),
    };
    call(
        client,
        WRITE,
        wire::Opaque::new(BYTES, sent_bytes(id, &piece)),
    )
}

fn listed(client: &mut Client) -> Vec<ForwardListener> {
    let said = read(client, LIST, &json!({})).unwrap();
    serde_json::from_slice(&said.bytes).unwrap()
}

fn news(client: &mut Client) -> Option<News> {
    let said = read(client, NEXT, &json!({})).unwrap();
    serde_json::from_slice(&said.bytes).unwrap()
}

fn spec() -> Value {
    json!(ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port: 0,
        host: "localhost".to_owned(),
        port: 80,
    })
}

/// Only this computer's own ports, and what its config lists besides. Who only
/// looks gets none.
#[test]
fn only_what_the_config_lists_is_reached_and_by_who_may_type() -> Tested {
    let home = tempfile::tempdir()?;
    let app = home.path().join("app.sock");
    let sockets = UnixListener::bind(&app)?;
    let app = app.to_str().ok_or("no path")?;
    configure(home.path(), &format!("[forward]\nallow = [\"{app}\"]\n"))?;
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    for to in [
        json!({"tcp": {"host": "192.0.2.1", "port": 80}}),
        json!({"tcp": {"host": "0.0.0.0", "port": 80}}),
        json!({"unix": "/run/other.sock"}),
    ] {
        let no = does::<u64>(&mut client, OPEN, &to).unwrap_err();
        assert!(no.message.contains("[forward] allow"), "{}", no.message);
    }
    does::<u64>(&mut client, OPEN, &json!({ "unix": app })).map_err(|no| no.message)?;
    sockets.accept()?;
    let mut outside = spec();
    outside["listen_host"] = json!("0.0.0.0");
    let no = does::<Value>(&mut client, LISTEN, &outside).unwrap_err();
    assert!(no.message.contains("only loopback"), "{}", no.message);

    let mut looker = Client::that_looks(&server.socket());
    for (method, args) in [
        (OPEN, json!({ "unix": app })),
        (LISTEN, spec()),
        (ANNOUNCE, spec()),
    ] {
        let no = does::<Value>(&mut looker, method, &args).unwrap_err();
        assert_eq!(no.code, ErrorCode::PermissionDenied, "{method}");
    }
    let no = read(&mut looker, NEXT, &json!({})).unwrap_err();
    assert_eq!(no.code, ErrorCode::PermissionDenied);
    Ok(())
}

#[test]
fn nothing_is_forwarded_where_the_config_says_so() {
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), "[forward]\ntcp = false\n").unwrap();
    let server = Server::at(home);
    let said = phux(&server, &["forward", "-L", "0:localhost:80"]);
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("[forward] tcp = false"), "{said:?}");
}

/// A connection is its client's alone. Bytes that are not next end it, and all
/// ends with the client.
#[test]
fn a_connection_belongs_to_its_client_and_loses_no_byte() -> Tested {
    let server = Server::new();
    let port = TcpListener::bind("127.0.0.1:0")?;
    let at = port.local_addr()?.port();
    let mut client = Client::new(&server.socket());
    let mut other = Client::new(&server.socket());
    let id = opens(&mut client, at).map_err(|no| no.message)?;
    let (mut there, _) = port.accept()?;
    assert!(sends(&mut other, id, 0, b"mine").is_err());
    does::<()>(&mut other, CLOSE, &json!(Named { id })).map_err(|no| no.message)?;
    sends(&mut client, id, 0, b"one").map_err(|no| no.message)?;
    sends(&mut client, id, 3, b"two").map_err(|no| no.message)?;
    let no = sends(&mut client, id, 3, b"two").unwrap_err();
    assert!(no.message.contains("out of order"), "{}", no.message);
    let mut heard = String::new();
    there.read_to_string(&mut heard)?;
    assert_eq!(heard, "onetwo");

    let mut open = Vec::new();
    for _ in 0..MOST_OPEN {
        opens(&mut client, at).map_err(|no| no.message)?;
        open.push(port.accept()?.0);
    }
    let no = opens(&mut client, at).unwrap_err();
    assert!(no.message.contains("close one"), "{}", no.message);
    drop(client);
    for mut one in open {
        assert_eq!(one.read(&mut [0; 1])?, 0);
    }
    Ok(())
}

#[test]
fn whoever_listens_hears_of_connections_and_that_another_ended_it() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let mut other = Client::new(&server.socket());
    let here: ForwardListener = does(&mut client, LISTEN, &spec()).map_err(|no| no.message)?;
    let mut came = TcpStream::connect(("127.0.0.1", here.spec.listen_port))?;
    let Some(News::Accepted { listener, id }) = news(&mut client) else {
        return Err("no news of a connection".into());
    };
    assert_eq!(listener, here.id);
    sends(&mut client, id, 0, b"hello").map_err(|no| no.message)?;
    let mut heard = [0; 5];
    came.read_exact(&mut heard)?;
    assert_eq!(&heard, b"hello");
    let told: ForwardListener = does(&mut other, ANNOUNCE, &spec()).map_err(|no| no.message)?;
    let all = listed(&mut other);
    assert_eq!(
        all.iter().map(|one| one.id).collect::<Vec<_>>(),
        [here.id, told.id]
    );
    assert_eq!(all[0].traffic.map(|traffic| traffic.active), Some(1));

    does::<()>(&mut other, STOP, &json!(Named { id: here.id })).map_err(|no| no.message)?;
    assert_eq!(news(&mut client), Some(News::Stopped { listener: here.id }));
    // What is connected goes on.
    sends(&mut client, id, 5, b"again").map_err(|no| no.message)?;
    came.read_exact(&mut heard)?;
    assert_eq!(&heard, b"again");
    drop(other);
    until("it has left", || {
        listed(&mut client).is_empty().then_some(())
    });
    Ok(())
}

/// More pieces are asked for than a client may have calls, and all of them
/// come. Keys and the screen go on.
#[test]
fn who_copies_much_still_types() -> Tested {
    const MANY: usize = 12;
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let block = made(&client.done(&Request::open_tab(
        session,
        None,
        &OpenTab::of(command(&["/bin/cat"])),
    )));
    let view = client.open_view(block, Some((80, 24)));
    let port = TcpListener::bind("127.0.0.1:0")?;
    let at = port.local_addr()?.port();
    let mut open = Vec::new();
    for _ in 0..MANY {
        open.push(opens(&mut client, at).map_err(|no| no.message)?);
        let (mut there, _) = port.accept()?;
        std::thread::spawn(move || while there.write_all(&vec![7; MOST_BYTES]).is_ok() {});
    }
    let mut waits = BTreeSet::new();
    for _ in 0..AT_ONCE {
        for id in &open {
            let request_id = 10_000 + u32::try_from(waits.len())?;
            waits.insert(request_id);
            client.send(BlockRead {
                request_id,
                caller: None,
                to: Box::new(wire::Target::Host),
                method: READ.to_owned(),
                args: wire::Opaque::new(JSON, json!(Named { id: *id }).to_string()),
                asked_by: None,
            });
        }
    }
    client.type_in(view, "typed\r");
    while !waits.is_empty() {
        match client.hear() {
            ToClient::BlockResult(piece) => assert!(waits.remove(&piece.request_id)),
            ToClient::Failed(no) => return Err(no.message.into()),
            _ => {}
        }
    }
    client.shows(view, "typed");
    // And other calls are answered.
    assert!(listed(&mut client).is_empty());
    let said = read(&mut client, READ, &json!(Named { id: open[0] }));
    let piece = said.ok().and_then(|said| read_came(&said.bytes));
    assert!(piece.is_none_or(|piece| piece.bytes.iter().all(|byte| *byte == 7)));
    Ok(())
}

/// The agent of whoever runs it, which here has no key, answers what runs in a
/// pane.
#[test]
fn an_ssh_agent_is_lent() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), "[forward]\nagent = true\n")?;
    let server = Server::at(home);
    let agent = server.home.path().join("agent.sock");
    let listener = UnixListener::bind(&agent)?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let mut asked = [0; 5];
            if stream.read_exact(&mut asked).is_ok() {
                drop(stream.write_all(&[0, 0, 0, 5, 12, 0, 0, 0, 0]));
            }
        }
    });
    let mut command = phux_command(server.home.path(), &server.socket());
    command.args(["forward", "--agent", "--yes"]);
    let runs = Runs::new({
        command.env("SSH_AUTH_SOCK", &agent);
        command
    });
    assert!(runs.line().contains("Serving your ssh-agent"));

    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let lists = "import os,socket,sys
print('ready',flush=True)
for l in sys.stdin:
  s=socket.socket(socket.AF_UNIX)
  s.connect(os.environ['SSH_AUTH_SOCK'])
  s.sendall(bytes([0,0,0,1,11]))
  n=int.from_bytes(s.recv(4),'big')
  print('got',s.recv(n).hex()+'.',flush=True)";
    let program = OpenTab::of(crate::life::command(&["python3", "-c", lists]));
    let block = made(&client.done(&Request::open_tab(session, None, &program)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "\r");
    client.shows(view, "got 0c00000000.");
    Ok(())
}
