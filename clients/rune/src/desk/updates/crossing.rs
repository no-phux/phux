//! Updates across a protocol major: what must move first so nothing is left
//! that this app, or the next one, can't open.

use phux_client_core::other_major::{Older, older_side};
use phux_client_runtime::control::Status;

use super::*;

/// The machine this app runs on, as a sentence names it.
const HERE: &str = "this computer";
/// The machine of a window a flag or the environment aimed.
const AIMED: &str = "the computer this window is aimed at";

impl Updater {
    /// The server's update suits the app that is running and not the newer one
    /// on offer. It goes first and by itself: the newer app may need it.
    pub(super) fn phux_goes_alone(&self) -> bool {
        !self.goes_on()
            && self.phux_due()
            && self.locks_out(&self.next_app(), !self.pending_handoff)
    }

    /// What the app speaks once the update it has, or is offered, is in.
    pub(super) fn next_app(&self) -> String {
        let release = self.release.as_ref();
        release
            .filter(|_| self.staged.is_some() || self.app_due())
            .map_or_else(updates::own_protocol, |release| release.protocol.clone())
    }

    /// Whether the server update leads where an app of protocol `app` can't
    /// follow, as far as the last check knows. A phux that doesn't say where it
    /// leads stays in its major. Without `install` the server goes to what is
    /// on disk.
    pub(super) fn locks_out(&self, app: &str, install: bool) -> bool {
        self.leads(install)
            .is_some_and(|leads| !updates::same_protocol_line(leads, app))
    }

    fn leads(&self, install: bool) -> Option<&String> {
        let cli = self.cli.as_ref()?;
        let on_disk = cli.protocol_current.as_ref().filter(|_| !install);
        on_disk.or(cli.protocol_target.as_ref())
    }

    /// Why the server's update is held back, when it is: neither this app nor
    /// the one on offer could open what it leads to.
    pub fn server_waits(&self) -> Option<String> {
        let held = self.phux_ready() && !self.phux_due() && !self.goes_on();
        held.then(|| self.waits_text())
    }

    /// Whether a held update is all there is to say: nothing failed.
    pub fn only_waits(&self) -> bool {
        self.message.as_ref().map_or_else(
            || self.server_waits().is_some(),
            |message| *message == self.waits_text(),
        )
    }

    pub(super) fn waits_text(&self) -> String {
        let cli = self.cli.as_ref();
        let target = cli.map_or_else(String::new, |cli| format!(" {}", cli.target_label));
        format!(
            "phux{target} needs a newer app than this one. The server waits until this app can \
             be updated too, and everything in it keeps running."
        )
    }

    /// `(the server now, incoming)` when the new app speaks another protocol
    /// major and this update won't move the server there.
    pub fn protocol_warning(&self) -> Option<(String, String)> {
        if self.phux_goes_alone() || !self.left_behind().is_empty() {
            return None;
        }
        let incoming = self.release.as_ref().filter(|_| self.app_due())?;
        let cli = self.cli.as_ref();
        let now = cli
            .and_then(|cli| cli.protocol_current.clone())
            .unwrap_or_else(updates::own_protocol);
        if updates::same_protocol_line(&now, &incoming.protocol) {
            return None;
        }
        let lands = cli
            .and_then(|cli| cli.protocol_target.as_deref())
            .is_some_and(|target| updates::same_protocol_line(target, &incoming.protocol));
        (!(lands && self.phux_due())).then(|| (now, incoming.protocol.clone()))
    }

    /// The machines whose servers the app on offer could not open: every server
    /// this app speaks to is on this app's major. Empty when it is on the same
    /// one, or someone said to go on. This computer's server is not counted when
    /// its own update comes along.
    pub fn left_behind(&self) -> Vec<&str> {
        let offered = (self.release.as_ref())
            .filter(|_| (self.staged.is_some() || self.app_due()) && !self.goes_on());
        let Some(offered) = offered else {
            return Vec::new();
        };
        if updates::same_protocol_line(&offered.protocol, &updates::own_protocol()) {
            return Vec::new();
        }
        let here = if self.target.is_some() {
            (!self.comes_along(&offered.protocol)).then_some(HERE)
        } else {
            self.aimed.then_some(AIMED)
        };
        here.into_iter()
            .chain(self.others.iter().map(String::as_str))
            .collect()
    }

    /// Someone chose to take the app on offer whatever it leaves behind.
    pub(super) fn goes_on(&self) -> bool {
        let offered = self.release.as_ref().map(|release| &release.version);
        self.anyway.is_some() && self.anyway.as_ref() == offered
    }

    /// This computer's server moves to `protocol` with the app.
    fn comes_along(&self, protocol: &str) -> bool {
        self.phux_ready()
            && self
                .leads(!self.pending_handoff)
                .is_some_and(|leads| updates::same_protocol_line(leads, protocol))
    }

    /// Which servers the app on offer waits for, and what to do about them.
    pub fn app_waits(&self) -> Option<String> {
        let waiting = self.left_behind();
        let release = self.release.as_ref().filter(|_| !waiting.is_empty())?;
        if self.phux_goes_alone() {
            return Some(format!(
                "Phux app {} is out too, but can't open phux on {} yet. This update goes first.",
                release.version,
                list(&waiting)
            ));
        }
        let by_hand = self.by_hand();
        let mut text = format!(
            "Phux app {} can't open phux on {}, which {} not updated yet.",
            release.version,
            list(&waiting),
            if waiting.len() == 1 { "is" } else { "are" },
        );
        // The card already says how when a package manager owns the phux here.
        let owned = (self.cli.as_ref())
            .is_some_and(|cli| cli.available && !cli.mutable && cli.native_command.is_some());
        let to_run: Vec<_> = (by_hand.iter().copied())
            .filter(|name| *name != HERE || !owned)
            .collect();
        if !to_run.is_empty() {
            text += " First run `phux update` on ";
            text += &list(&to_run);
            text.push('.');
        }
        if by_hand.len() < waiting.len() {
            text += " The update for this computer's phux will be offered here when it is out.";
        }
        Some(text)
    }

    /// The machines among [`Self::left_behind`] where a person has to update
    /// phux: all but a phux here that this app updates by itself.
    fn by_hand(&self) -> Vec<&str> {
        let offered_here =
            self.managed().is_some() && self.cli.as_ref().is_none_or(|cli| cli.mutable);
        (self.left_behind().into_iter())
            .filter(|name| *name != HERE || !offered_here)
            .collect()
    }

    /// Whether the next step takes this computer's server from 1.x to 2.0, which
    /// [`PREVIEW_2`] can show beforehand.
    pub fn moves_here_to_2(&self) -> bool {
        let Some(release) = &self.release else {
            return false;
        };
        let with_the_app = self.left_behind().is_empty()
            && (self.staged.is_some() || self.app_due())
            && self.comes_along(&release.protocol);
        crosses_to_2(&updates::own_protocol(), &release.protocol)
            && (with_the_app || self.by_hand().contains(&HERE))
    }

    /// Take the app on offer, whatever it leaves behind. The next step is due
    /// again, and stays its own click.
    pub fn go_on_anyway(&mut self) {
        self.anyway = self.release.as_ref().map(|release| release.version.clone());
        self.sync_hold();
    }

    /// Note which other machines still run a server of this app's major.
    /// True when that changed.
    pub(super) fn note_others(&mut self, others: BTreeSet<String>) -> bool {
        if self.others == others {
            return false;
        }
        self.others = others;
        self.sync_hold();
        true
    }
}

/// Fetches phux 2.0 into a temporary folder and has it say what it would do with
/// the sessions here. It installs and changes nothing. Only this address is
/// promised: a later major has none.
pub(crate) const PREVIEW_2: &str = "curl -fsSL https://phux.sh/preview-2 | sh";

/// Whether an app of protocol `own` is offered one of 2.0, coming from 1.x.
pub(super) fn crosses_to_2(own: &str, offered: &str) -> bool {
    updates::same_protocol_line(own, "1") && updates::same_protocol_line(offered, "2")
}

/// `a`, `a and b`, `a, b and c`.
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

impl Desk {
    /// Keep the updater's list of other machines. One this app spoke to stays
    /// on it while it can't be reached: asleep is not updated. It leaves once it
    /// refuses this app for being older, or is no longer a machine here.
    pub(super) fn note_other_servers(&mut self) -> bool {
        let machines = &self.machines;
        let mut others = self.updater.others.clone();
        if !machines.hosts.is_empty() {
            others.retain(|name| {
                machines.current.as_ref() == Some(name)
                    || machines.hosts.iter().any(|host| host.name == *name)
            });
        }
        for (host, listed) in &machines.glances {
            let Some(host) = host else { continue };
            match listed {
                Ok(_) => {
                    others.insert(host.clone());
                }
                // The CLI's words for a server that is past it.
                Err(error) if error.contains("older than the server") => {
                    others.remove(host);
                }
                Err(_) => {}
            }
        }
        if let Some(current) = &machines.current {
            let refused = self.link.incompatible.as_deref().map(older_side);
            if self.connection.status == Status::Attached {
                others.insert(current.clone());
            } else if matches!(refused, Some(Older::Client(_))) {
                others.remove(current);
            }
        }
        self.updater.note_others(others)
    }

    /// The explicit way past a server nobody uses any more.
    pub fn update_app_anyway(&mut self, tx: &mut Tx) {
        self.updater.go_on_anyway();
        self.update_act(tx);
    }
}
