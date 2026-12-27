//! The servers the QUIC live cases dial: a released phux 1.x on loopback,
//! and one that only a relay leads to.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use phux_dial::relay::{RelayRuntime, cert_fingerprint, config_in};
use phux_old_server::{OldServer, Pairing};
use tokio::sync::oneshot;

use super::*;

/// A released server on loopback QUIC, which admits only the devices it
/// enrolled, and a phone that it enrolled.
pub(super) struct QuicServer {
    pub(super) old: OldServer,
    pub(super) pairing: Pairing,
    key: Arc<dyn DeviceKey>,
    chain: String,
}

impl QuicServer {
    pub(super) fn start() -> Self {
        let old = OldServer::setup().session(SESSION).listen().start();
        let (pairing, key) = (old.pair(), test_key());
        let phone = RemoteClient::new(quic(&pairing), 80, 24, Some(pairing.leaf.clone()), None);
        phone.set_authority_pin(Some(pairing.authority.clone()));
        let chain = phone
            .enroll_device(pairing.ticket.clone(), Arc::clone(&key))
            .expect("the ticket enrolls the device key");
        Self {
            old,
            pairing,
            key,
            chain,
        }
    }

    /// The enrolled phone, which pins what `phux pair` said.
    pub(super) fn phone(&self) -> Arc<RemoteClient> {
        self.phone_pinning(Some(self.pairing.authority.clone()))
    }

    /// The same phone with `authority` for the server's.
    pub(super) fn phone_pinning(&self, authority: Option<String>) -> Arc<RemoteClient> {
        let leaf = Some(self.pairing.leaf.clone());
        let phone = RemoteClient::new(quic(&self.pairing), 80, 24, leaf, None);
        phone.set_authority_pin(authority);
        phone
            .set_device_identity(self.chain.clone(), Arc::clone(&self.key))
            .expect("identity");
        phone
    }
}

pub(super) fn quic(pairing: &Pairing) -> String {
    format!("quic://{}", pairing.quic)
}

/// A relay in this process, and behind it a released server that reaches it
/// only through its `[[connector]]`: the phone dials the relay and meets the
/// server end to end inside the relayed stream (ADR-0154 item 5).
pub(super) struct RelayedServer {
    relay: SocketAddr,
    relay_pin: String,
    authority: String,
    pub(super) ticket: String,
    token: String,
    pub(super) observed_sni: Arc<Mutex<Vec<String>>>,
    // The server goes first: it holds a tunnel through the relay.
    _old: OldServer,
    _relay: Relay,
}

pub(super) const ROUTE: &str = "phone-route";

/// What serves the relay; dropping it stops it.
struct Relay {
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Serves a relay that knows [`ROUTE`] by `tunnel`; says where, and its pin.
fn start_relay(tunnel: &str, seen: Arc<Mutex<Vec<String>>>) -> (Relay, SocketAddr, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().to_path_buf();
    std::fs::write(state.join("relay-tokens"), format!("{tunnel} {ROUTE}\n")).expect("route");
    let (shutdown, stopped) = oneshot::channel::<()>();
    let (ready, bound) = std::sync::mpsc::channel();
    let thread = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let config = config_in(SocketAddr::from(([127, 0, 0, 1], 0)), &state);
            let relay = RelayRuntime::new(config).with_observed_consumer_sni(seen);
            let relay = relay.bind().expect("bind relay");
            let pin = cert_fingerprint(&state.join("relay-cert.pem")).expect("relay pin");
            ready.send((relay.local_addr(), pin)).expect("ready");
            let stopped = async move {
                let _ = stopped.await;
            };
            relay.serve(stopped).await.expect("relay");
        });
    });
    let relay = Relay {
        shutdown: Some(shutdown),
        thread: Some(thread),
        _dir: dir,
    };
    let (addr, pin) = bound.recv().expect("relay up");
    (relay, addr, pin)
}

impl RelayedServer {
    pub(super) fn start() -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let tunnel = "31".repeat(32);
        let observed_sni = Arc::new(Mutex::new(Vec::new()));
        let (serving, relay, relay_pin) = start_relay(&tunnel, Arc::clone(&observed_sni));
        let dir = tempfile::tempdir().expect("tempdir");
        let token_file = dir.path().join("connector-token");
        std::fs::write(&token_file, format!("{tunnel}\n")).expect("secret");
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600))
            .expect("chmod");
        let connector = format!(
            "[[connector]]\nrelay = \"{relay}\"\ntoken-file = \"{}\"\ncert-fingerprint = \"{relay_pin}\"",
            token_file.display()
        );
        let old = OldServer::setup()
            .session(SESSION)
            .listen()
            .config(&connector)
            .start_in(dir);
        let Pairing {
            authority,
            ticket,
            token,
            ..
        } = old.pair();
        Self {
            relay,
            relay_pin,
            authority,
            ticket,
            token,
            observed_sni,
            _old: old,
            _relay: serving,
        }
    }

    pub(super) fn client(&self) -> Arc<RemoteClient> {
        let client = RemoteClient::new_routed(
            format!("quic://{}", self.relay),
            80,
            24,
            Some(self.relay_pin.clone()),
            Some(self.token.clone()),
            ROUTE.to_owned(),
        )
        .expect("valid relay route");
        client.set_authority_pin(Some(self.authority.clone()));
        client
    }
}

/// A device key for the binding, in software (the phone's is in its
/// keystore; the binding cannot tell).
pub(super) struct TestKey(phux_client_runtime::enroll::SoftwareSigner);

impl DeviceKey for TestKey {
    fn public_point(&self) -> Vec<u8> {
        phux_client_runtime::enroll::DeviceSigner::public_point(&self.0)
    }

    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, DeviceKeyError> {
        phux_client_runtime::enroll::DeviceSigner::sign(&self.0, &message)
            .map_err(|reason| DeviceKeyError::Failed { reason })
    }
}

pub(super) fn test_key() -> Arc<dyn DeviceKey> {
    Arc::new(TestKey(
        phux_client_runtime::enroll::SoftwareSigner::generate(),
    ))
}
