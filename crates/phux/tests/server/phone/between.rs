//! The network between a phone and a computer, which can go quiet or be
//! replaced by another one.

use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::server::SOON;

/// How long a thread reads before it looks whether it is to end.
const LOOKS: Duration = Duration::from_millis(5);

/// What passes.
#[derive(Debug, Clone, Copy)]
struct Now {
    /// To the computer.
    up: bool,
    /// To the phone.
    down: bool,
    /// Which network it is. Nothing of one before is ever heard again.
    which: u32,
    /// It takes that long for each piece to the computer.
    slow: Duration,
    /// What becomes of the one before.
    old: Old,
    /// How many pieces to the computer could not pass.
    held: u32,
    /// What still goes one way or the other: on this one, and on the one before.
    open: u32,
    old_open: u32,
    over: bool,
}

/// A network that another one took the place of.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Old {
    Gone,
    /// It is silent and keeps what it has.
    Held,
    /// What it kept arrives.
    Late,
}

impl Now {
    fn is(self, which: u32) -> bool {
        let is_old = self.old != Old::Gone && self.which == which + 1;
        (self.which == which || is_old) && !self.over
    }

    const fn open_on(&mut self, which: u32) -> &mut u32 {
        if self.which == which {
            &mut self.open
        } else {
            &mut self.old_open
        }
    }

    /// Whether anything of that network passes, where the newest one does.
    fn passes(self, which: u32, newest: bool) -> bool {
        if self.which == which {
            newest
        } else {
            self.old == Old::Late
        }
    }
}

#[derive(Debug)]
struct Net {
    now: Mutex<Now>,
    turned: Condvar,
}

impl Net {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            now: Mutex::new(Now {
                up: true,
                down: true,
                which: 0,
                slow: Duration::ZERO,
                old: Old::Gone,
                held: 0,
                open: 0,
                old_open: 0,
                over: false,
            }),
            turned: Condvar::new(),
        })
    }

    fn now(&self) -> Now {
        *self.now.lock().unwrap()
    }

    fn turns(&self, how: impl FnOnce(&mut Now)) {
        how(&mut self.now.lock().unwrap());
        self.turned.notify_all();
    }

    /// Something of that network to the computer waits.
    fn holds(&self) {
        self.turns(|now| now.held += 1);
    }

    /// So many directions are open now.
    fn begins(&self, which: u32, ways: u32) {
        self.turns(|now| *now.open_on(which) += ways);
    }

    /// One of them is over.
    fn ends(&self, which: u32) {
        self.turns(|now| {
            let open = now.open_on(which);
            *open = open.saturating_sub(1);
        });
    }

    fn sees(&self, what: &str, is: impl Fn(&Now) -> bool) {
        let waited = self
            .turned
            .wait_timeout_while(self.now.lock().unwrap(), SOON, |now| !is(now))
            .unwrap()
            .1;
        assert!(!waited.timed_out(), "never: {what}");
    }

    /// Wait that long, or until it is over.
    fn passes(&self, time: Duration) {
        let now = self.now.lock().unwrap();
        drop(self.turned.wait_timeout_while(now, time, |now| !now.over));
    }

    fn waits(&self, until: impl Fn(&Now) -> bool) -> Now {
        let now = self.now.lock().unwrap();
        *self.turned.wait_while(now, |now| !until(now)).unwrap()
    }
}

/// Carries to one address until it is dropped.
#[derive(Debug)]
pub struct Between {
    pub at: SocketAddr,
    net: Arc<Net>,
}

impl Drop for Between {
    fn drop(&mut self) {
        self.net.turns(|now| now.over = true);
        // Whoever waits for a connection gets one.
        drop(TcpStream::connect(self.at));
    }
}

impl Between {
    /// What the computer says is lost.
    pub fn loses_answers(&self) {
        self.net.turns(|now| now.down = false);
    }

    /// What the phone says is lost.
    pub fn loses_questions(&self) {
        self.net.turns(|now| now.up = false);
    }

    /// What the phone says takes its time.
    pub fn is_slow(&self, slow: Duration) {
        self.net.turns(|now| now.slow = slow);
    }

    /// Everything passes again.
    pub fn is_back(&self) {
        self.net
            .turns(|now| (now.up, now.down, now.held) = (true, true, 0));
    }

    /// Wait until something that the phone said can't pass.
    pub fn holds(&self) {
        self.net.sees("what the phone says", |now| now.held > 0);
    }

    /// Another network, on which everything passes.
    pub fn changes(&self) {
        self.net.turns(|now| {
            *now = Now {
                up: true,
                down: true,
                which: now.which + 1,
                slow: Duration::ZERO,
                old: Old::Gone,
                held: 0,
                open: 0,
                old_open: now.open,
                over: false,
            };
        });
    }

    /// Another network, while the one before is silent and not over.
    pub fn goes_beside(&self) {
        self.changes();
        self.net.turns(|now| now.old = Old::Held);
    }

    /// All that the silent one kept arrives, and the computer is done with it:
    /// it hangs up there after it has heard the last.
    pub fn lets_go(&self) {
        self.net.turns(|now| now.old = Old::Late);
        self.net
            .sees("the end of the one before", |now| now.old_open == 0);
    }

    /// Datagrams.
    pub fn udp(to: SocketAddr) -> io::Result<Self> {
        let front = Arc::new(UdpSocket::bind("127.0.0.1:0")?);
        front.set_read_timeout(Some(LOOKS))?;
        let (at, net) = (front.local_addr()?, Net::new());
        let passes = net.clone();
        thread::spawn(move || {
            let mut backs = HashMap::new();
            // What can't pass is lost, unless it arrives late.
            let mut held: Vec<(u32, Arc<UdpSocket>, Vec<u8>)> = Vec::new();
            let mut bytes = [0; 16384];
            while !passes.now().over {
                let came = front.recv_from(&mut bytes);
                let now = passes.now();
                if now.old == Old::Late && !held.is_empty() {
                    for (which, back, bytes) in std::mem::take(&mut held) {
                        if now.is(which) {
                            send(&back, &bytes);
                        }
                    }
                    passes.turns(|now| now.old_open = 0);
                }
                let Ok((len, from)) = came else {
                    continue;
                };
                // One that was open before is not known on another network.
                let (which, back) = backs.entry(from).or_insert_with(|| {
                    let back = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
                    back.connect(to).unwrap();
                    back.set_read_timeout(Some(LOOKS)).unwrap();
                    let (passes, front, down) = (passes.clone(), front.clone(), back.clone());
                    thread::spawn(move || answers(&passes, now.which, &down, &front, from));
                    (now.which, back)
                });
                if now.is(*which) && now.passes(*which, now.up) {
                    send(back, &bytes[..len]);
                } else {
                    if held.is_empty() {
                        passes.begins(*which, 1);
                    }
                    held.push((*which, back.clone(), bytes[..len].to_vec()));
                    passes.holds();
                }
            }
        });
        Ok(Self { at, net })
    }

    /// Connections. What can't pass waits, as in a real one.
    pub fn tcp(to: SocketAddr) -> io::Result<Self> {
        let front = TcpListener::bind("127.0.0.1:0")?;
        let (at, net) = (front.local_addr()?, Net::new());
        let passes = net.clone();
        thread::spawn(move || {
            for near in front.incoming() {
                let now = passes.now();
                if now.over {
                    return;
                }
                let (Ok(near), Ok(far)) = (near, TcpStream::connect(to)) else {
                    continue;
                };
                passes.begins(now.which, 2);
                let (near2, far2) = (near.try_clone().unwrap(), far.try_clone().unwrap());
                let (up, down) = (passes.clone(), passes.clone());
                thread::spawn(move || {
                    let passes = |now: &Now| (now.up, now.slow);
                    carry(&near, &far, &up, now.which, passes, || up.holds());
                    hangs_up(&far, &up, now.which);
                });
                thread::spawn(move || {
                    let passes = |now: &Now| (now.down, Duration::ZERO);
                    carry(&far2, &near2, &down, now.which, passes, || {});
                    hangs_up(&near2, &down, now.which);
                });
            }
        });
        Ok(Self { at, net })
    }
}

fn send(to: &UdpSocket, bytes: &[u8]) {
    drop(to.send(bytes));
}

fn answers(net: &Net, which: u32, from: &UdpSocket, front: &UdpSocket, to: SocketAddr) {
    let mut bytes = [0; 16384];
    while net.now().is(which) {
        let Ok(len) = from.recv(&mut bytes) else {
            continue;
        };
        let now = net.now();
        if now.passes(which, now.down) {
            drop(front.send_to(&bytes[..len], to));
        }
    }
}

/// The other side hears that it is over, unless its network is gone.
fn hangs_up(to: &TcpStream, net: &Net, which: u32) {
    if net.now().is(which) {
        drop(to.shutdown(Shutdown::Write));
    }
    net.ends(which);
    net.waits(|now| !now.is(which));
    // Neither side hears that a network is gone.
    net.waits(|now| now.over);
}

fn carry(
    mut from: &TcpStream,
    mut to: &TcpStream,
    net: &Net,
    which: u32,
    passes: fn(&Now) -> (bool, Duration),
    holds: impl Fn(),
) {
    use io::ErrorKind::{TimedOut, WouldBlock};
    from.set_read_timeout(Some(LOOKS)).unwrap();
    let mut bytes = [0; 16384];
    while net.now().is(which) {
        let len = match from.read(&mut bytes) {
            Ok(0) => return,
            Ok(len) => len,
            Err(why) if matches!(why.kind(), WouldBlock | TimedOut) => continue,
            Err(_) => return,
        };
        if !net.now().passes(which, passes(&net.now()).0) {
            holds();
        }
        let now = net.waits(|now| now.passes(which, passes(now).0) || !now.is(which));
        net.passes(passes(&now).1);
        if now.is(which) && to.write_all(&bytes[..len]).is_err() {
            return;
        }
    }
}
