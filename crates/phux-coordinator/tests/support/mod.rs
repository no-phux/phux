//! Shared helpers for the coordinator integration tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::missing_const_for_fn,
    clippy::struct_field_names,
    unreachable_pub,
    dead_code,
    reason = "test assertions and per-file helper subsets"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use phux_coordinator::{
    AuthorityGuard, BindingEndReason, BindingId, BindingRef, Command, CommandEnvelope, Coordinator,
    IncarnationId, LocalWitness, ManualClock, ObjectiveId, OperationId, OperationResult,
    Precondition, Principal, RetentionPolicy, RunId, SignalId, WorkSessionId,
};

/// Wall-clock start for manual-clock tests.
pub const START: u64 = 1_700_000_000;

/// One temp dir holding a store path, a manual clock, and a witness.
///
/// The witness outlives any `Coordinator` so a restart keeps the same
/// activation witness, as a real host would.
pub struct Setup {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
    pub clock: Arc<ManualClock>,
    pub witness: LocalWitness,
}

impl Setup {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("coordinator-v1.sqlite");
        Self {
            _dir: dir,
            path,
            clock: Arc::new(ManualClock::new(START)),
            witness: LocalWitness::new().expect("witness"),
        }
    }

    pub fn open(&self) -> Coordinator {
        Coordinator::open_with_clock(&self.path, self.clock.clone()).expect("open")
    }

    pub fn open_at(&self, path: &Path) -> Coordinator {
        Coordinator::open_with_clock(path, self.clock.clone()).expect("open")
    }

    pub fn activate(&self, coordinator: &mut Coordinator) -> AuthorityGuard {
        coordinator.activate(&self.witness).expect("activate")
    }
}

pub fn principal() -> Principal {
    Principal::generate().expect("principal")
}

pub fn create_objective(objective_id: ObjectiveId) -> Command {
    Command::CreateObjective {
        objective_id,
        document_schema: 1,
        document: "objective document".to_owned(),
    }
}

pub fn create_run(objective_id: ObjectiveId, run_id: RunId) -> Command {
    Command::CreateRun {
        objective_id,
        run_id,
        attempt: 1,
    }
}

pub fn create_session(run_id: RunId, work_session_id: WorkSessionId) -> Command {
    Command::CreateWorkSession {
        run_id,
        work_session_id,
    }
}

pub fn binding_ref(label: &str) -> BindingRef {
    BindingRef {
        owner_authority_fingerprint: [9; 32],
        owner_incarnation: IncarnationId::generate().expect("incarnation"),
        resource_id: format!("l1/resource/terminal/{label}"),
    }
}

pub fn open_binding(
    work_session_id: WorkSessionId,
    binding_id: BindingId,
    reference: BindingRef,
) -> Command {
    Command::OpenBinding {
        work_session_id,
        binding_id,
        reference,
    }
}

pub fn end_binding(binding_id: BindingId) -> Command {
    Command::EndBinding {
        binding_id,
        reason: BindingEndReason::Completed,
    }
}

pub fn add_signal(work_session_id: WorkSessionId, signal_id: SignalId) -> Command {
    Command::AddSignal {
        work_session_id,
        signal_id,
        kind: phux_coordinator::SignalKind::Policy,
        message: "needs a decision".to_owned(),
    }
}

pub fn retention(operation_result_secs: u64) -> RetentionPolicy {
    RetentionPolicy {
        operation_result_secs,
        event_bytes: 1024 * 1024,
        artifact_bytes: 1024 * 1024,
    }
}

pub fn change_retention(operation_result_secs: u64) -> Command {
    Command::ChangeRetention {
        policy: retention(operation_result_secs),
    }
}

pub fn submit_op(
    coordinator: &mut Coordinator,
    guard: &AuthorityGuard,
    principal: Principal,
    operation_id: OperationId,
    command: Command,
    preconditions: Vec<Precondition>,
) -> Result<OperationResult, phux_coordinator::Error> {
    coordinator.submit(
        guard,
        CommandEnvelope {
            operation_id,
            principal,
            command,
            preconditions,
        },
    )
}

pub fn submit_result(
    coordinator: &mut Coordinator,
    guard: &AuthorityGuard,
    principal: Principal,
    command: Command,
    preconditions: Vec<Precondition>,
) -> Result<OperationResult, phux_coordinator::Error> {
    submit_op(
        coordinator,
        guard,
        principal,
        OperationId::generate().expect("operation"),
        command,
        preconditions,
    )
}

pub fn submit(
    coordinator: &mut Coordinator,
    guard: &AuthorityGuard,
    principal: Principal,
    command: Command,
) -> OperationResult {
    submit_result(coordinator, guard, principal, command, Vec::new()).expect("submit")
}

pub fn submit_objective_and_run(
    coordinator: &mut Coordinator,
    guard: &AuthorityGuard,
    principal: Principal,
    objective_id: ObjectiveId,
    run_id: RunId,
) {
    submit(
        coordinator,
        guard,
        principal,
        create_objective(objective_id),
    );
    submit(
        coordinator,
        guard,
        principal,
        create_run(objective_id, run_id),
    );
}

/// Ids of one explicit objective -> run -> work session -> binding chain.
pub struct Work {
    pub objective_id: ObjectiveId,
    pub run_id: RunId,
    pub work_session_id: WorkSessionId,
    pub binding_id: BindingId,
    pub signal_id: SignalId,
}

/// Create the whole chain with one op per object.
pub fn create_work(
    coordinator: &mut Coordinator,
    guard: &AuthorityGuard,
    principal: Principal,
) -> Work {
    let objective_id = ObjectiveId::generate().expect("objective");
    let run_id = RunId::generate().expect("run");
    let work_session_id = WorkSessionId::generate().expect("session");
    let binding_id = BindingId::generate().expect("binding");
    let signal_id = SignalId::generate().expect("signal");
    submit_objective_and_run(coordinator, guard, principal, objective_id, run_id);
    submit(
        coordinator,
        guard,
        principal,
        create_session(run_id, work_session_id),
    );
    submit(
        coordinator,
        guard,
        principal,
        open_binding(work_session_id, binding_id, binding_ref("1")),
    );
    submit(
        coordinator,
        guard,
        principal,
        add_signal(work_session_id, signal_id),
    );
    Work {
        objective_id,
        run_id,
        work_session_id,
        binding_id,
        signal_id,
    }
}

/// Read the entire event log in bounded pages.
pub fn all_events(
    coordinator: &Coordinator,
    guard: &AuthorityGuard,
) -> Vec<phux_coordinator::Event> {
    let mut events = Vec::new();
    let mut cut = phux_coordinator::EventCut::ZERO;
    loop {
        let page = coordinator
            .events_after(guard, cut, phux_coordinator::MAX_EVENT_PAGE)
            .expect("events page");
        let Some(last) = page.last() else {
            return events;
        };
        cut = phux_coordinator::EventCut::after(last.sequence);
        events.extend(page);
    }
}

pub fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

pub fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(".lock");
    db.with_file_name(name)
}

/// Spawn this test binary's `name` test as a child with extra env vars.
pub fn spawn_self(name: &str, env: &[(&str, &str)]) -> std::process::Child {
    let mut command = std::process::Command::new(std::env::current_exe().expect("exe"));
    command
        .args(["--exact", name, "--test-threads=1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    command.spawn().expect("spawn child")
}

/// Name of the currently running test, for re-execing it as a child.
pub fn current_test_name() -> String {
    std::thread::current()
        .name()
        .expect("test thread is named")
        .to_owned()
}

// ---------------------------------------------------------------------------
// Cross-process durable witness for crash-boundary tests.
// ---------------------------------------------------------------------------

use phux_coordinator::{
    ActivationCertificate, ActivationRequest, AuthorityWitness, Error, MAX_CERTIFICATE_SECS,
};

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct WitnessFileState {
    last_epoch: u64,
    activation_sequence: u64,
    lease: Option<WitnessLeaseFile>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct WitnessLeaseFile {
    version: u8,
    witness_id: String,
    coordinator_id: String,
    activation_sequence: u64,
    authority_epoch: u64,
    incarnation_id: String,
    fencing_token: String,
    issued_at: u64,
    expires_at: u64,
}

/// A file-backed witness shared by separate test processes, with the same
/// one-lease and strictly-advancing-epoch rules as `LocalWitness`.
#[derive(Debug)]
pub struct FileWitness {
    path: PathBuf,
    witness_id: [u8; 16],
    _guard: std::sync::Mutex<()>,
}

impl FileWitness {
    pub fn open(path: &Path) -> Self {
        let witness_id = [
            0xAB, 0x5A, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC,
            0xDD, 0xEE,
        ];
        if !path.exists() {
            let state = WitnessFileState::default();
            std::fs::write(path, serde_json::to_string(&state).expect("encode witness"))
                .expect("write witness");
        }
        Self {
            path: path.to_path_buf(),
            witness_id,
            _guard: std::sync::Mutex::new(()),
        }
    }

    fn load(&self) -> WitnessFileState {
        let text = std::fs::read_to_string(&self.path).expect("read witness");
        serde_json::from_str(&text).expect("decode witness")
    }

    fn save(&self, state: &WitnessFileState) {
        let text = serde_json::to_string(state).expect("encode witness");
        std::fs::write(&self.path, text).expect("write witness");
    }

    fn to_lease(cert: &ActivationCertificate) -> WitnessLeaseFile {
        let mut witness_id = [0u8; 16];
        witness_id.copy_from_slice(&cert.witness_id);
        WitnessLeaseFile {
            version: cert.version,
            witness_id: hex_bytes(&witness_id),
            coordinator_id: cert.coordinator_id.to_hex(),
            activation_sequence: cert.activation_sequence.get(),
            authority_epoch: cert.authority_epoch.get(),
            incarnation_id: cert.incarnation_id.to_hex(),
            fencing_token: hex_bytes(&cert.fencing_token),
            issued_at: cert.issued_at,
            expires_at: cert.expires_at,
        }
    }

    fn from_lease(lease: &WitnessLeaseFile) -> ActivationCertificate {
        let mut witness_id = [0u8; 16];
        witness_id.copy_from_slice(&unescape_hex(&lease.witness_id));
        let mut fencing_token = [0u8; 32];
        fencing_token.copy_from_slice(&unescape_hex(&lease.fencing_token));
        ActivationCertificate {
            version: lease.version,
            witness_id,
            coordinator_id: phux_coordinator::CoordinatorId::parse(&lease.coordinator_id)
                .expect("coordinator id"),
            activation_sequence: phux_coordinator::ActivationSequence::new(
                lease.activation_sequence,
            )
            .expect("sequence"),
            authority_epoch: phux_coordinator::AuthorityEpoch::new(lease.authority_epoch)
                .expect("epoch"),
            incarnation_id: phux_coordinator::IncarnationId::parse(&lease.incarnation_id)
                .expect("incarnation"),
            fencing_token,
            issued_at: lease.issued_at,
            expires_at: lease.expires_at,
        }
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unescape_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

impl AuthorityWitness for FileWitness {
    fn last_epoch(
        &self,
        coordinator_id: phux_coordinator::CoordinatorId,
    ) -> Result<Option<phux_coordinator::AuthorityEpoch>, Error> {
        let _ = coordinator_id;
        let state = self.load();
        if state.last_epoch == 0 {
            Ok(None)
        } else {
            Ok(Some(phux_coordinator::AuthorityEpoch::new(
                state.last_epoch,
            )?))
        }
    }

    fn activate(
        &self,
        request: &ActivationRequest,
        now_secs: u64,
    ) -> Result<ActivationCertificate, Error> {
        let mut state = self.load();
        if let Some(lease) = &state.lease {
            if now_secs < lease.expires_at {
                return Err(Error::ActivationRefused(
                    phux_coordinator::ActivationRefusal::LeaseActive,
                ));
            }
            state.lease = None;
        }
        if request.authority_epoch.get() <= state.last_epoch {
            return Err(Error::ActivationRefused(
                phux_coordinator::ActivationRefusal::EpochNotAdvancing,
            ));
        }
        let sequence = state
            .activation_sequence
            .checked_add(1)
            .ok_or(Error::CounterOverflow {
                counter: "ActivationSequence",
            })?;
        let activation_sequence = phux_coordinator::ActivationSequence::new(sequence)?;
        let mut fencing_token = [0u8; 32];
        fencing_token[..8].copy_from_slice(&sequence.to_be_bytes());
        fencing_token[8..16].copy_from_slice(&request.authority_epoch.get().to_be_bytes());
        let certificate = ActivationCertificate {
            version: 1,
            witness_id: self.witness_id,
            coordinator_id: request.coordinator_id,
            activation_sequence,
            authority_epoch: request.authority_epoch,
            incarnation_id: request.incarnation_id,
            fencing_token,
            issued_at: now_secs,
            expires_at: now_secs.saturating_add(MAX_CERTIFICATE_SECS),
        };
        state.last_epoch = request.authority_epoch.get();
        state.activation_sequence = sequence;
        state.lease = Some(Self::to_lease(&certificate));
        self.save(&state);
        Ok(certificate)
    }

    fn relinquish(&self, certificate: &ActivationCertificate) -> Result<(), Error> {
        let mut state = self.load();
        let Some(lease) = &state.lease else {
            return Err(Error::ActivationRefused(
                phux_coordinator::ActivationRefusal::CertificateMismatch,
            ));
        };
        let live = Self::from_lease(lease);
        if live.authority_epoch != certificate.authority_epoch
            || live.activation_sequence != certificate.activation_sequence
            || live.fencing_token != certificate.fencing_token
        {
            return Err(Error::ActivationRefused(
                phux_coordinator::ActivationRefusal::CertificateMismatch,
            ));
        }
        state.lease = None;
        self.save(&state);
        Ok(())
    }
}
