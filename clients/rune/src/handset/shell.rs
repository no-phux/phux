//! The shell's state and the app loop's hooks: launch, links, worker
//! results, switching computers by swapping the Desk in place.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

use rune::{Tx, Waker};

use super::pairing::{Effect, Flow, Job, Outcome, PAIR_COMMAND, Problem, is_pairing_link, redact};
use super::store::{Computer, Issued, Opened, Store};
use crate::mobile::{self, Configuration, DeviceSigner, HostKind, State};

/// A worker's answer, under the generation it was started with.
struct Done {
    generation: u64,
    outcome: Outcome,
    /// The saved computer, opened on the worker so the UI thread never
    /// waits on the key store for it.
    opened: Option<Result<Opened, String>>,
}

/// Pairing, saved computers and the choice between them, drawn by
/// [`super::view`] in place of the terminal while [`Self::shown`].
pub(crate) struct Shell {
    store: Store,
    pub(crate) flow: Flow,
    /// The saved computers as last read, most recently paired first.
    pub(crate) computers: Vec<Computer>,
    /// The endpoint the Desk has open; none while it is the stand-in.
    pub(crate) current: Option<String>,
    /// Covering the Desk.
    pub(crate) shown: bool,
    /// The list's "Pair another computer": the welcome's instructions over it.
    pub(crate) adding: bool,
    /// A computer the person asked to forget, awaiting their confirmation.
    pub(crate) forgetting: Option<String>,
    waker: Option<Waker>,
    sender: mpsc::Sender<Done>,
    results: mpsc::Receiver<Done>,
}

impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shell")
            .field("flow", &self.flow)
            .field("computers", &self.computers.len())
            .field("current", &self.current)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Shell {
    pub(crate) fn new(store: Store) -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            computers: store.computers(),
            store,
            flow: Flow::default(),
            current: None,
            shown: true,
            adding: false,
            forgetting: None,
            waker: None,
            sender,
            results,
        }
    }

    /// The problem to show: the flow's.
    pub(crate) const fn problem(&self) -> Option<&Problem> {
        self.flow.problem.as_ref()
    }

    fn refresh(&mut self) {
        self.computers = self.store.computers();
    }

    /// The saved computers, over the open one (`Desk::toggle_machines`).
    /// Shown in the handler that asked, not on a later poll: Rune runs no
    /// poll after every kind of input.
    pub(crate) fn show_computers(&mut self) {
        self.refresh();
        self.shown = true;
        self.adding = false;
    }

    fn receive(&mut self, link: &str) {
        let (_, discard) = self.flow.receive(link);
        self.discard(discard);
        self.adding = false;
        self.forgetting = None;
        self.shown = true;
    }

    fn discard(&self, issued: Option<Arc<Issued>>) {
        if let Some(issued) = issued {
            let store = self.store.clone();
            std::thread::spawn(move || store.discard(&issued.key));
        }
    }

    fn start(&self, job: Job) {
        let store = self.store.clone();
        let current = self.flow.generation();
        let sender = self.sender.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let done = run(job, &store, &current);
            let _ = sender.send(done);
            if let Some(wake) = waker {
                wake();
            }
        });
    }
}

/// Run one job: enroll with a fresh device key and save, or retry a save.
fn run(job: Job, store: &Store, current: &AtomicU64) -> Done {
    let (generation, outcome) = match job {
        Job::Enroll {
            generation,
            invite,
            key,
        } => {
            let outcome = match enroll(&invite.configuration, &invite.ticket, key) {
                Err(error) => Outcome::Failed(error),
                // A pairing cancelled while it enrolled saves nothing.
                Ok(_) if current.load(Ordering::SeqCst) != generation => Outcome::Dropped,
                Ok(issued) => save(store, issued, &invite.name),
            };
            (generation, outcome)
        }
        Job::Save {
            generation,
            issued,
            name,
        } => (generation, save(store, issued, &name)),
    };
    let opened = match &outcome {
        Outcome::Saved(computer) => Some(store.open(&computer.endpoint, false)),
        _ => None,
    };
    Done {
        generation,
        outcome,
        opened,
    }
}

fn save(store: &Store, issued: Arc<Issued>, name: &str) -> Outcome {
    store
        .save(&issued, Some(name))
        .map_or_else(|_| Outcome::Unsaved(issued), Outcome::Saved)
}

/// Enroll this phone's fresh device `key` with `ticket`. Blocks on the
/// network. The error never carries the ticket or the token.
fn enroll(
    configuration: &serde_json::Value,
    ticket: &str,
    key: Arc<super::identity::DeviceKey>,
) -> Result<Arc<Issued>, String> {
    let token = configuration["token"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let hide = |error: String| redact(error, &[ticket, &token]);
    let parsed: Configuration =
        serde_json::from_value(configuration.clone()).map_err(|_| "Invalid pairing.".to_owned())?;
    let target = parsed.enrollment_target().map_err(hide)?;
    let signer: Arc<dyn DeviceSigner> = key.clone();
    let enrolled = mobile::enroll_target_blocking(&target, ticket, signer).map_err(hide)?;
    Ok(Arc::new(Issued {
        configuration: configuration.clone(),
        chain_pem: enrolled.chain_pem,
        key,
    }))
}

/// The Desk for an opened computer, under Rune's own host.
fn desk_for(opened: Opened) -> Result<State, String> {
    let configuration: Configuration = serde_json::from_value(opened.configuration)
        .map_err(|_| "The saved pairing is unreadable. Pair this computer again.".to_owned())?;
    mobile::state_for_host(configuration, Some(opened.signer), HostKind::Rune)
}

/// A Desk with no computer, under the shell. It never dials: [`setup`]
/// leaves it unlistened, so its target is never reached.
fn stand_in() -> State {
    let target = phux_client_runtime::Target::uds("/nonexistent");
    mobile::with_host(target, None, HostKind::Rune)
}

fn with_shell(mut desk: State, shell: Shell) -> State {
    if let Some(native) = desk.native.as_mut() {
        native.handset = Some(Box::new(shell));
    }
    desk
}

/// The app's first state: the computer opened last, else the welcome. A
/// saved computer that cannot open leaves the shell up with the reason.
pub(crate) fn launch(store: Store) -> State {
    let mut shell = Shell::new(store);
    let Some(last) = shell.store.last() else {
        return with_shell(stand_in(), shell);
    };
    match shell.store.open(&last.endpoint, true).and_then(desk_for) {
        Ok(desk) => {
            shell.current = Some(last.endpoint);
            shell.shown = false;
            with_shell(desk, shell)
        }
        Err(why) => {
            shell.flow.problem = Some(Problem::new(format!("Couldn't open {}", last.label()), why));
            with_shell(stand_in(), shell)
        }
    }
}

pub(crate) fn shell(desk: &State) -> Option<&Shell> {
    desk.native.as_ref()?.handset.as_deref()
}

fn shell_mut(desk: &mut State) -> Option<&mut Shell> {
    desk.native.as_mut()?.handset.as_deref_mut()
}

/// The shell to draw instead of the terminal, when it covers it.
pub(crate) fn showing(desk: &State) -> Option<&Shell> {
    shell(desk).filter(|shell| shell.shown)
}

/// `AppSpec::setup`: keep the waker for workers and a later Desk; only a
/// Desk with a computer listens.
pub(crate) fn setup(desk: &mut State, waker: Waker) {
    let connected = shell_mut(desk).is_none_or(|shell| {
        shell.waker = Some(waker.clone());
        shell.current.is_some()
    });
    if connected {
        desk.listen(waker);
    }
}

/// `AppSpec::poll`: land worker results, then poll the Desk when it has
/// one.
pub(crate) fn poll(desk: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let landed = land(desk);
    let connected = shell(desk).is_none_or(|shell| shell.current.is_some());
    let polled = connected && desk.poll(clock, tx);
    landed | polled
}

fn land(desk: &mut State) -> bool {
    let mut changed = false;
    loop {
        let Some(shell) = shell_mut(desk) else {
            return changed;
        };
        let Ok(done) = shell.results.try_recv() else {
            return changed;
        };
        changed = true;
        let saved = matches!(done.outcome, Outcome::Saved(_));
        let effect = shell.flow.finished(done.generation, done.outcome);
        if saved {
            shell.refresh();
        }
        if let Effect::Connect(computer) = effect {
            let opened = done
                .opened
                .unwrap_or_else(|| shell.store.open(&computer.endpoint, false));
            switch(desk, &computer, opened);
        }
    }
}

/// `App::on_open_url`: a pairing link stages a review; any other link is
/// the open Desk's.
pub(crate) fn open_url(desk: &mut State, url: &str, tx: &mut Tx) {
    let connected = shell(desk).is_none_or(|shell| shell.current.is_some());
    match shell_mut(desk) {
        Some(shell) if is_pairing_link(url) => shell.receive(url),
        _ if connected => desk.open_from_system(url, tx),
        _ => {}
    }
}

/// Replace the Desk with `computer`'s, carrying the shell across. The old
/// Desk drops here: its views are released and its client shut down. On
/// failure the old Desk stays and the shell says why.
fn switch(desk: &mut State, computer: &Computer, opened: Result<Opened, String>) {
    let Some(native) = desk.native.as_mut() else {
        return;
    };
    let Some(mut shell) = native.handset.take() else {
        return;
    };
    match opened.and_then(desk_for) {
        Ok(next) => swap(desk, shell, &computer.endpoint, next),
        Err(why) => {
            shell.flow.problem = Some(Problem::new(
                format!("Couldn't open {}", computer.label()),
                why,
            ));
            shell.shown = true;
            native.handset = Some(shell);
        }
    }
}

/// Put `next`, the Desk for `endpoint`, in place of `desk`, carrying the
/// shell across and over it.
fn swap(desk: &mut State, mut shell: Box<Shell>, endpoint: &str, next: State) {
    shell.current = Some(endpoint.to_owned());
    shell.shown = false;
    shell.adding = false;
    shell.forgetting = None;
    let waker = shell.waker.clone();
    *desk = with_shell(next, *shell);
    if let Some(waker) = waker {
        desk.listen(waker);
    }
}

/// "Paste pairing link": the clipboard's text, as if the system had
/// opened it.
pub(crate) fn paste(tx: &mut Tx) {
    tx.read_clipboard(|desk: &mut State, content, _| {
        let Some(shell) = shell_mut(desk) else {
            return;
        };
        let text = content.text().trim();
        if text.is_empty() {
            shell.flow.problem = Some(Problem::new(
                "There's no link to paste",
                format!(
                    "Copy the whole link that {PAIR_COMMAND} prints on your computer, then try \
                     again."
                ),
            ));
            return;
        }
        let text = text.to_owned();
        shell.receive(&text);
    });
}

/// The shell's buttons.
impl State {
    pub(crate) fn handset_confirm(&mut self, _: &mut Tx) {
        if let Some(shell) = shell_mut(self)
            && let Some(job) = shell.flow.confirm()
        {
            shell.start(job);
        }
    }

    pub(crate) fn handset_cancel(&mut self, _: &mut Tx) {
        if let Some(shell) = shell_mut(self) {
            let discard = shell.flow.cancel();
            shell.discard(discard);
        }
    }

    pub(crate) fn handset_dismiss_problem(&mut self, _: &mut Tx) {
        if let Some(shell) = shell_mut(self) {
            shell.flow.problem = None;
        }
    }

    /// Back to the open computer's terminal.
    pub(crate) fn handset_close(&mut self, tx: &mut Tx) {
        self.handset_cancel(tx);
        if let Some(shell) = shell_mut(self)
            && shell.current.is_some()
        {
            shell.shown = false;
            shell.adding = false;
            shell.forgetting = None;
        }
    }

    /// "Look around first": the demo host, until a computer is paired.
    pub(crate) fn handset_demo(&mut self, _: &mut Tx) {
        let Some(shell) = self
            .native
            .as_mut()
            .and_then(|native| native.handset.take())
        else {
            return;
        };
        let next = mobile::demo::state(HostKind::Rune);
        swap(self, shell, mobile::DEMO_ENDPOINT, next);
    }

    pub(crate) fn handset_add(&mut self, adding: bool) {
        if let Some(shell) = shell_mut(self) {
            shell.adding = adding;
            shell.forgetting = None;
        }
    }

    /// Open a saved computer: the open one just closes the shell.
    pub(crate) fn handset_choose(&mut self, endpoint: &str, tx: &mut Tx) {
        let Some(shell) = shell_mut(self) else {
            return;
        };
        if shell.current.as_deref() == Some(endpoint) {
            return self.handset_close(tx);
        }
        if shell.flow.is_busy() {
            return;
        }
        let Some(computer) = shell
            .computers
            .iter()
            .find(|c| c.endpoint == endpoint)
            .cloned()
        else {
            return;
        };
        let opened = shell.store.open(endpoint, false);
        switch(self, &computer, opened);
    }

    /// Ask, then forget (`confirmed`), a computer other than the open one.
    pub(crate) fn handset_forget(&mut self, endpoint: Option<&str>, confirmed: bool) {
        let Some(shell) = shell_mut(self) else {
            return;
        };
        let Some(endpoint) = endpoint else {
            shell.forgetting = None;
            return;
        };
        // The open computer stays; a pairing's save must not race the file.
        if shell.current.as_deref() == Some(endpoint) || shell.flow.is_busy() {
            return;
        }
        if !confirmed {
            shell.forgetting = Some(endpoint.to_owned());
            return;
        }
        shell.forgetting = None;
        if let Err(why) = shell.store.forget(endpoint) {
            shell.flow.problem = Some(Problem::new("Couldn't forget that computer", why));
        }
        shell.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handset::store::tests::issued;
    use rune::credentials::Credentials;

    #[test]
    fn launch_without_a_saved_computer_shows_the_shell_over_a_stand_in() {
        let desk = launch(Store::at(None, Credentials::memory()));
        let shell = showing(&desk).expect("the shell covers the stand-in");
        assert!(shell.current.is_none());
        assert!(shell.computers.is_empty());
        assert!(desk.connection.client.is_none());
    }

    #[test]
    fn launch_with_a_saved_computer_opens_it_resuming() {
        let dir = std::env::temp_dir().join(format!("phux-handset-launch-{}", std::process::id()));
        let store = Store::at(Some(dir.join("computers.json")), Credentials::memory());
        let saved = store.save(&issued("mini.local"), Some("mini")).unwrap();
        let desk = launch(store);
        let shell = shell(&desk).unwrap();
        assert!(!shell.shown);
        assert_eq!(shell.current.as_deref(), Some(saved.endpoint.as_str()));
        assert!(desk.link.prefer_remembered, "a saved computer resumes");
        assert_eq!(desk.native.as_ref().unwrap().host, HostKind::Rune);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_pairing_link_from_the_system_stages_a_review() {
        let mut desk = launch(Store::at(None, Credentials::memory()));
        let link = format!(
            "phux://connect?quic=quic://mini.local:8788&fp={}&ca=sha256:{}&token={}&enroll={}",
            "ab".repeat(32),
            "cd".repeat(32),
            "ef".repeat(32),
            "12".repeat(32)
        );
        shell_mut(&mut desk).unwrap().shown = false;
        let mut rt = crate::test_support::app(desk, (393.0, 852.0), 2.0);
        rt.update(|desk, tx| open_url(desk, &link, tx));
        let shell = showing(&rt.state).expect("a link brings the shell up");
        assert!(matches!(
            shell.flow.stage,
            super::super::pairing::Stage::Review(_)
        ));
    }
}
