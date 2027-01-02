//! Resolving and applying the pane occupant's identity.

use std::os::fd::RawFd;
use std::time::Instant;

use phux_core::process::PortsRecord;
use phux_resource::proc_query::LineModes;
use phux_terminal_api::agent_detect::Ran;
use tracing::trace;

use super::rules::RuleSet;
use super::{
    AgentDetector, DetectOutcome, IDENTIFY_ACQUIRE_POLL, IDENTIFY_ACQUIRE_WINDOW,
    PORTS_UNANSWERED_CONFIRMATIONS, identify, identify_recheck,
};
#[cfg(doc)]
use super::{STARTUP_GRACE, VACANT_CONFIRMATIONS};

/// Who the detector asks about the PTY's foreground process group. A unit
/// test cannot create a real one, so it injects its own.
pub(super) trait IdentitySource {
    /// The cheap half: foreground pgid only.
    fn pgid(&self, master_fd: Option<RawFd>) -> Option<i32>;

    /// The full answer: pgid, argv, and manifest match.
    fn observe(
        &self,
        master_fd: Option<RawFd>,
        pane_child_pid: Option<i32>,
        rules: &RuleSet,
    ) -> (identify::Occupancy, Option<identify::PaneOccupant>);

    /// The TCP ports the tree under `pane_child_pid` listens on; `None`
    /// when that cannot be asked.
    fn listening_ports(&self, pane_child_pid: Option<i32>) -> Option<PortsRecord>;
}

/// The kernel's answer.
pub(super) struct KernelIdentity;

impl IdentitySource for KernelIdentity {
    fn pgid(&self, master_fd: Option<RawFd>) -> Option<i32> {
        identify::foreground_pgid(master_fd)
    }

    fn observe(
        &self,
        master_fd: Option<RawFd>,
        pane_child_pid: Option<i32>,
        rules: &RuleSet,
    ) -> (identify::Occupancy, Option<identify::PaneOccupant>) {
        identify::foreground_observation(master_fd, pane_child_pid, rules)
    }

    fn listening_ports(&self, pane_child_pid: Option<i32>) -> Option<PortsRecord> {
        phux_resource::proc_query::listening_ports(pane_child_pid?)
    }
}

impl AgentDetector {
    /// Identity, cheap first: the periodic full recheck runs as always, and
    /// between rechecks a `tcgetpgrp` mismatch against [`Self::last_pgid`]
    /// triggers an early one. A recycled pgid is invisible here and left to
    /// the full recheck, and so is an `exec`, which keeps the pgid, unless a
    /// hook's report waits to hear whose it is.
    pub(super) fn maybe_identify(
        &mut self,
        now: Instant,
        master_fd: Option<RawFd>,
        pane_child_pid: Option<i32>,
    ) -> Option<DetectOutcome> {
        if now >= self.next_identify || self.hook_waits(now) {
            return self.reidentify(now, master_fd, pane_child_pid);
        }
        let probed = self.identity.pgid(master_fd);
        if let Some(pgid) = probed
            && Some(pgid) != self.last_pgid
        {
            // Cheap probe disagrees; re-derive now.
            return self.reidentify(now, master_fd, pane_child_pid);
        }
        None
    }

    /// Re-derive identity in full (pgid and argv). `Some` means the identity
    /// step alone resolves the tick.
    fn reidentify(
        &mut self,
        now: Instant,
        master_fd: Option<RawFd>,
        pane_child_pid: Option<i32>,
    ) -> Option<DetectOutcome> {
        let (found, occupant) = self
            .identity
            .observe(master_fd, pane_child_pid, &self.rules);
        if let Some(mut occupant) = occupant {
            self.join(&mut occupant);
            self.occupant.observe(occupant);
        }
        // The ports ride the same cadence: a full recheck, never a tick.
        let ports = self.identity.listening_ports(pane_child_pid);
        self.observe_ports(ports);
        self.apply_identity(now, found)
    }

    /// Offer a reading of the tty's modes ([`proc_query::line_modes`]): a
    /// change rewrites the occupant record with the new `password` and
    /// `line_mode` at once, without waiting for the next identity recheck.
    /// An unreadable tty changes nothing; before the first identity there is
    /// no record to rewrite, and the reading joins it then.
    ///
    /// [`proc_query::line_modes`]: phux_resource::proc_query::line_modes
    pub(crate) fn observe_line_modes(&mut self, reading: Option<LineModes>) {
        let Some(modes) = reading.filter(|m| *m != self.modes) else {
            return;
        };
        self.modes = modes;
        self.rewrite_occupant();
    }

    /// Offer the shell's last command, which joins the record as the modes do.
    pub(crate) fn observe_ran(&mut self, ran: Ran) {
        self.ran = ran;
        self.rewrite_occupant();
    }

    fn rewrite_occupant(&mut self) {
        if let Some(mut occupant) = self.occupant.latest().cloned() {
            self.join(&mut occupant);
            self.occupant.observe(occupant);
        }
    }

    /// Add what does not come from the process.
    fn join(&self, occupant: &mut identify::PaneOccupant) {
        occupant.password = self.modes.password;
        occupant.line_mode = self.modes.line;
        occupant.ran = self.ran.clone();
    }

    /// Offer a port sample. A failed query is held once (a root caught
    /// mid-`exec`), and a second in a row is published as "cannot tell",
    /// so a root that turned unreadable (an `exec sudo`) never leaves its
    /// last list standing.
    fn observe_ports(&mut self, answer: Option<PortsRecord>) {
        if answer.is_some() {
            self.ports_unanswered = 0;
        } else {
            self.ports_unanswered = self.ports_unanswered.saturating_add(1);
            if self.ports_unanswered < PORTS_UNANSWERED_CONFIRMATIONS {
                return;
            }
        }
        self.ports.observe(answer);
    }

    /// The manifest's name for `kind`, or the slug itself.
    pub(super) fn manifest_name(&self, kind: &str) -> String {
        self.rules.name_of(kind)
    }

    /// Everything after the kernel answered who owns the foreground group.
    /// The transition table, in full:
    ///
    /// | observation | prior identity | action |
    /// |---|---|---|
    /// | `Unresolved` | any | HOLD. Touch nothing. `Quiet`. |
    /// | `Vacant` | none | `Quiet`. |
    /// | `Vacant` | some, streak < [`VACANT_CONFIRMATIONS`] | `Quiet`. |
    /// | `Vacant` | some, streak reached | drop identity, `Retract`. |
    /// | `Agent` | none | acquire; `Quiet` through the startup grace. |
    /// | `Agent`, different kind OR different pgid | some | re-acquire **and** `Reidentified`. |
    /// | `Agent`, same kind, same pgid | some | fall through to the screen. |
    ///
    /// At most one event per tick: `Retract` and `Reidentified` short-circuit,
    /// and the re-anchored [`STARTUP_GRACE`] keeps a new occupant's `State`
    /// strictly after its correction.
    fn apply_identity(
        &mut self,
        now: Instant,
        occupancy: identify::Occupancy,
    ) -> Option<DetectOutcome> {
        use identify::Occupancy;

        // Remember this full resolution's pgid for the cheap probe
        // (`Unresolved` carries none).
        if let Some(pgid) = occupancy.pgid() {
            self.last_pgid = Some(pgid);
        }

        let acquiring = !matches!(occupancy, Occupancy::Agent { .. })
            && now < self.started + IDENTIFY_ACQUIRE_WINDOW;
        self.next_identify = now
            + if acquiring {
                IDENTIFY_ACQUIRE_POLL
            } else {
                identify_recheck()
            };

        match occupancy {
            // A failed query is not an observation: hold, and never advance
            // the vacancy streak.
            Occupancy::Unresolved => {
                trace!("agent-detect: occupancy unresolved; holding");
                Some(DetectOutcome::Quiet)
            }
            Occupancy::Vacant { .. } => Some(self.apply_vacancy()),
            Occupancy::Agent { kind, occupant } => self.apply_agent(now, kind, occupant),
        }
    }
}
