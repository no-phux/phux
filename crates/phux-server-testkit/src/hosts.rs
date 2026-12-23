//! Several private hosts and the links between them, for tests of what
//! happens to one host's blocks on another's screen.
//!
//! How a host is started is left to a [`Starter`], so the same tests' rig
//! serves the 1.x server and the 2.0 one. Every host has a directory of its
//! own ([`Home`]) and reaches another only through a [`Link`], which a test
//! can cut, slow down, point at another machine, or make lose its answers.
//!
//! Runs on a `LocalSet` ([`crate::run_local`]).

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

mod link;

pub use link::Link;

/// Where one host lives. Whatever it stores goes in here, so starting again
/// at the same home is the same machine restarted, and another home is
/// another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    dir: PathBuf,
}

impl Home {
    fn new(tmp: &Path, name: &str, machine: u32) -> Self {
        let dir = tmp.join(format!("{name}{machine}"));
        if let Err(why) = std::fs::create_dir(&dir) {
            panic!("no directory for {name}: {why}");
        }
        Self { dir }
    }

    /// Its directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where its clients connect.
    pub fn socket(&self) -> PathBuf {
        self.dir.join("s.sock")
    }
}

/// Another host that one is to link to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dial {
    /// What it calls that host.
    pub name: String,
    /// Where to reach it: this end of a [`Link`].
    pub at: SocketAddr,
}

/// A host that was started.
pub struct Started<R> {
    /// Whatever stops it again.
    pub running: R,
    /// Where other hosts reach it, if they can.
    pub takes_links_at: Option<SocketAddr>,
}

/// Starts and stops one kind of host.
pub trait Starter {
    /// A host that runs.
    ///
    /// Dropping it must stop the host: nothing else does when a test fails.
    type Running;

    /// Start the host called `name` in `home`, linking to each of `dials`.
    /// Those may not answer yet. Returns once clients can connect.
    fn start(
        &self,
        name: &str,
        home: &Home,
        dials: &[Dial],
    ) -> impl Future<Output = Started<Self::Running>>;

    /// Stop it, and return once nothing of it runs.
    fn stop(&self, running: Self::Running) -> impl Future<Output = ()>;
}

/// Hosts by name, and a link for each that dials another.
pub struct Hosts<S: Starter> {
    starter: S,
    all: BTreeMap<String, One<S::Running>>,
    /// By who dials and who is dialed.
    links: BTreeMap<(String, String), Link>,
    /// The order they were given in, which is the order they start in.
    order: Vec<String>,
    tmp: TempDir,
}

struct One<R> {
    home: Home,
    machine: u32,
    running: Option<R>,
    dials: Vec<Dial>,
}

impl<S: Starter> Hosts<S> {
    /// Start each host, in this order, with the names of those it dials. Two
    /// may dial each other.
    ///
    /// # Panics
    ///
    /// When one dials a host that is not among them, or one that takes no
    /// links.
    pub async fn start(starter: S, hosts: &[(&str, &[&str])]) -> Self {
        let tmp = TempDir::new().unwrap_or_else(|why| panic!("no directory: {why}"));
        let mut new = Self {
            starter,
            all: BTreeMap::new(),
            links: BTreeMap::new(),
            order: hosts.iter().map(|(name, _)| (*name).to_owned()).collect(),
            tmp,
        };
        for (name, dialed) in hosts {
            let mut dials = Vec::new();
            for to in *dialed {
                assert!(new.order.iter().any(|host| host == to), "no host {to}");
                // It leads nowhere until that host runs.
                let link = Link::open().await;
                dials.push(Dial {
                    name: (*to).to_owned(),
                    at: link.addr(),
                });
                new.links
                    .insert(((*name).to_owned(), (*to).to_owned()), link);
            }
            let one = One {
                home: Home::new(new.tmp.path(), name, 1),
                machine: 1,
                running: None,
                dials,
            };
            let taken = new.all.insert((*name).to_owned(), one);
            assert!(taken.is_none(), "two hosts called {name}");
        }
        for name in new.order.clone() {
            new.run(&name).await;
        }
        new
    }

    /// Where a host lives now.
    pub fn home(&self, name: &str) -> &Home {
        &self.one(name).home
    }

    /// A host that runs.
    pub fn running(&self, name: &str) -> &S::Running {
        let running = self.one(name).running.as_ref();
        running.unwrap_or_else(|| panic!("{name} was stopped"))
    }

    /// The link by which `from` dials `to`.
    pub fn link(&self, from: &str, to: &str) -> &Link {
        let ends = (from.to_owned(), to.to_owned());
        let link = self.links.get(&ends);
        link.unwrap_or_else(|| panic!("{from} does not dial {to}"))
    }

    /// Stop a host. Its links stay, and lead nowhere.
    pub async fn stop(&mut self, name: &str) {
        for link in self.links_to(name) {
            link.lead_to(None);
        }
        let running = self.one_mut(name).running.take();
        let running = running.unwrap_or_else(|| panic!("{name} was stopped already"));
        self.starter.stop(running).await;
    }

    /// Start a stopped host again where it lived: the same machine, in a new
    /// process.
    pub async fn resume(&mut self, name: &str) {
        self.run(name).await;
    }

    /// Stop a host and start it again.
    pub async fn restart(&mut self, name: &str) {
        self.stop(name).await;
        self.resume(name).await;
    }

    /// Put another machine, with nothing stored on it, in a host's place:
    /// under its name and at the end of its links. What the old one had stays
    /// in the [`Home`] this returns.
    pub async fn replace(&mut self, name: &str) -> Home {
        if self.one(name).running.is_some() {
            self.stop(name).await;
        }
        let machine = self.one(name).machine + 1;
        let home = Home::new(self.tmp.path(), name, machine);
        let one = self.one_mut(name);
        one.machine = machine;
        let old = std::mem::replace(&mut one.home, home);
        self.run(name).await;
        old
    }

    /// Stop every host that runs, the last one started first.
    pub async fn shutdown(mut self) {
        for name in self.order.clone().iter().rev() {
            if self.one(name).running.is_some() {
                self.stop(name).await;
            }
        }
    }

    async fn run(&mut self, name: &str) {
        let one = self.one(name);
        assert!(one.running.is_none(), "{name} runs already");
        let started = self.starter.start(name, &one.home, &one.dials).await;
        for link in self.links_to(name) {
            let at = started.takes_links_at;
            assert!(at.is_some(), "{name} is dialed and takes no links");
            link.lead_to(at);
        }
        self.one_mut(name).running = Some(started.running);
    }

    fn links_to(&self, name: &str) -> impl Iterator<Item = &Link> {
        let links = self.links.iter();
        links
            .filter(move |((_, to), _)| to == name)
            .map(|(_, link)| link)
    }

    fn one(&self, name: &str) -> &One<S::Running> {
        let one = self.all.get(name);
        one.unwrap_or_else(|| panic!("no host {name}"))
    }

    fn one_mut(&mut self, name: &str) -> &mut One<S::Running> {
        let one = self.all.get_mut(name);
        one.unwrap_or_else(|| panic!("no host {name}"))
    }
}
