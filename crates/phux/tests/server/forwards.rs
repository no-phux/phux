//! Ports that a client reaches through the server, and the other way round.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use phux_client_core::blocks::{OpenTab, Request};
use serde_json::{Value, json};

use crate::box_there::Any;
use crate::cli::phux_command;
use crate::client::Client;
use crate::life::{command, made, session};
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A `phux forward` that goes on, and is ended with the test.
pub struct Runs {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Runs {
    pub fn new(mut command: Command) -> Self {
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

    /// The same, unless it ended without one.
    pub fn port_if_any(&self) -> Option<u16> {
        let line = self.lines.recv_timeout(crate::server::SOON).ok()?;
        port_in(&line)
    }

    /// The port that it says next that something listens on.
    pub fn port(&self) -> u16 {
        port_in(&self.line()).unwrap()
    }
}

fn port_in(line: &str) -> Option<u16> {
    let at = line.strip_prefix("Forwarding ")?.split(' ').next()?;
    at.rsplit(':').next()?.parse().ok()
}

impl Drop for Runs {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// A port here that says back all that it hears, once that is over.
pub fn echoes() -> u16 {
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
pub fn says_back(port: u16, text: &[u8]) -> std::io::Result<Vec<u8>> {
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
