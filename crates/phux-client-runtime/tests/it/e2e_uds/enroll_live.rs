//! How a phone gets in the first time: a ticket enrolls a key that only the
//! phone holds, directly or through a relay, and nobody else with it.

use super::*;
use phux_client_runtime::TlsClientIdentity;
use phux_client_runtime::enroll::{DeviceSigner, enroll_target_blocking, held_identity};

mod relayed;

/// A key in software; the phone's is in its keystore.
struct Key(rcgen::KeyPair);

impl Key {
    fn generate() -> Arc<dyn DeviceSigner> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        Arc::new(Self(key))
    }
}

impl DeviceSigner for Key {
    fn public_point(&self) -> Vec<u8> {
        rcgen::PublicKeyData::der_bytes(&self.0).to_vec()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        rcgen::SigningKey::sign(&self.0, message).map_err(|error| error.to_string())
    }
}

/// Enrolls `key`; says the chain it got.
async fn enroll(
    target: &Target,
    ticket: &str,
    key: &Arc<dyn DeviceSigner>,
) -> Result<String, String> {
    let (target, ticket, key) = (target.clone(), ticket.to_owned(), Arc::clone(key));
    let enrolled =
        tokio::task::spawn_blocking(move || enroll_target_blocking(&target, &ticket, key));
    enrolled.await.unwrap().map(|device| device.chain_pem)
}

/// `target` for whoever has `chain` and `key`.
fn with(target: &Target, chain: &str, key: Arc<dyn DeviceSigner>) -> Target {
    let mut target = target.clone();
    target.client_identity = TlsClientIdentity::Held(held_identity(chain, key).unwrap());
    target
}

/// `target` is refused before it attaches.
async fn refused(target: Target) {
    let client = Runtime::connect(target, options()).unwrap();
    wait_until("the refusal", || client.last_error().is_some()).await;
    assert!(!client.with_control(|control| control.attached_once()));
    client.close();
}

#[test]
fn a_ticket_enrolls_one_key_and_only_that_key_gets_in() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let pairing = server.pair().unwrap();
        let mut target = Target::quic(pairing.quic.to_string());
        target.cert_fingerprint = Some(pairing.leaf);
        let (key, ticket) = (Key::generate(), pairing.ticket);

        // A phone that pins no authority is refused before it spends the
        // ticket: the authority comes from the link, never from the reply.
        let unpinned = enroll(&target, &ticket, &key).await.unwrap_err();
        assert!(unpinned.contains("`ca`"), "{unpinned}");

        target.authority.ca = Some(pairing.authority);
        refused(target.clone()).await;
        let chain = enroll(&target, &ticket, &key).await.unwrap();
        assert!(!chain.contains("PRIVATE KEY"));

        // The ticket is spent.
        let replayed = enroll(&target, &ticket, &Key::generate()).await;
        let replayed = replayed.unwrap_err();
        assert!(replayed.contains("enrollment refused"), "{replayed}");
        // The chain is public; with another key it is worth nothing.
        refused(with(&target, &chain, Key::generate())).await;

        // A later launch has the stored chain and the key.
        let client = Runtime::connect(with(&target, &chain, key), options()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        client.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}
