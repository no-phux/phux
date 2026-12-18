//! This phone's device keys: one P-256 key per enrollment, behind the
//! [`DeviceSigner`] seam the runtime signs enrollment CSRs and TLS
//! handshakes through.
//!
//! # Security posture
//!
//! The private key is **Keystore-wrapped, not Keystore-resident**. It is
//! generated in process memory, and its PKCS#8 bytes are written through
//! [`Credentials::system`], which on Android seals them with a
//! non-exportable `AndroidKeyStore` AES-256-GCM key in app-private storage
//! (the Keychain on macOS). Every signature is made in this process, so the
//! key is in memory whenever the app holds a connection. This is weaker than
//! the iOS host, whose key lives in the Secure Enclave and never leaves it:
//! a process compromise here can copy the key, where on iOS it can only use
//! it while it lasts. A Keystore-resident EC signer (`KeyPairGenerator` with
//! `PURPOSE_SIGN`, reached through JNI) implements the same [`DeviceSigner`]
//! and replaces [`DeviceKey`] without changing any caller.
//!
//! # One key per enrollment
//!
//! As on iOS, every enrollment makes a fresh key: a key a computer has
//! registered, or revoked, is never enrolled again, a failed enrollment
//! leaves every saved, working identity untouched, and two computers cannot
//! correlate this phone by its key. The key is created lazily, when the
//! person confirms a pairing, and reused for every later connection to that
//! computer through its `key_id`.

use std::sync::Arc;

use rune::credentials::{CredentialError, Credentials};
use sha2::{Digest, Sha256};

use crate::mobile::DeviceSigner;

/// The credential service a device key is kept under, by its `key_id`.
const KEY_SERVICE: &str = "sh.phux.rune.handset.device-key.";
/// The account every device key is written with.
const KEY_ACCOUNT: &str = "pkcs8";

/// An in-memory P-256 signing key and its PKCS#8 encoding.
pub(crate) struct DeviceKey {
    pair: rcgen::KeyPair,
}

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceKey")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}

impl DeviceKey {
    /// A fresh key from the system's randomness.
    pub(crate) fn generate() -> Result<Self, String> {
        rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map(|pair| Self { pair })
            .map_err(|_| "This phone couldn't create its device key.".to_owned())
    }

    /// The key a PKCS#8 document holds; P-256 only.
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        let pair = rcgen::KeyPair::try_from(der)
            .map_err(|_| "The saved device key is unreadable.".to_owned())?;
        if !pair.is_compatible(&rcgen::PKCS_ECDSA_P256_SHA256) {
            return Err("The saved device key is not a P-256 key.".to_owned());
        }
        Ok(Self { pair })
    }

    /// The PKCS#8 document to keep.
    pub(crate) fn pkcs8(&self) -> Vec<u8> {
        self.pair.serialize_der()
    }

    /// The public tag naming this key in a saved computer: the first 16
    /// bytes of the SHA-256 of its public point, in hex. It names the key
    /// without being it, so it may sit in the plain computers file.
    pub(crate) fn key_id(&self) -> String {
        hex(&Sha256::digest(self.public_point())[..16])
    }
}

impl DeviceSigner for DeviceKey {
    fn public_point(&self) -> Vec<u8> {
        // rcgen's raw public key for P-256 is the X9.62 uncompressed point.
        rcgen::PublicKeyData::der_bytes(&self.pair).to_vec()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        rcgen::SigningKey::sign(&self.pair, message)
            .map_err(|_| "The device key could not sign.".to_owned())
    }
}

/// `bytes` in lower-case hex.
pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Where device keys are kept: the platform credential store in the app, a
/// memory store in tests.
#[derive(Clone, Debug)]
pub(crate) struct Keys {
    store: Credentials,
}

impl Keys {
    pub(crate) const fn new(store: Credentials) -> Self {
        Self { store }
    }

    fn service(key_id: &str) -> Result<String, String> {
        if key_id.is_empty() || !key_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("The device key tag is invalid.".to_owned());
        }
        Ok(format!("{KEY_SERVICE}{key_id}"))
    }

    /// Keep `key` under its own tag. Blocks on the credential store.
    pub(crate) fn save(&self, key: &DeviceKey) -> Result<(), String> {
        let service = Self::service(&key.key_id())?;
        self.store
            .write(&service, KEY_ACCOUNT, &key.pkcs8())
            .map_err(|error| failure("save", &error))
    }

    /// The signer for a saved computer's `key_id`. Blocks on the store.
    pub(crate) fn load(&self, key_id: &str) -> Result<Arc<dyn DeviceSigner>, String> {
        let service = Self::service(key_id)?;
        let stored = self
            .store
            .read(&service)
            .map_err(|error| failure("open", &error))?
            .ok_or("This phone no longer holds the device key for that computer. Pair it again.")?;
        let key = DeviceKey::from_pkcs8(stored.secret())?;
        if key.key_id() != key_id {
            return Err("The saved device key does not match its computer. Pair it again.".into());
        }
        Ok(Arc::new(key))
    }

    /// Remove the key tagged `key_id`; removing one already gone succeeds.
    pub(crate) fn discard(&self, key_id: &str) -> Result<(), String> {
        let service = Self::service(key_id)?;
        self.store
            .delete(&service)
            .map(|_| ())
            .map_err(|error| failure("remove", &error))
    }
}

/// A store failure, in words that mention the device key (so pairing
/// classifies it) and nothing the store said about its contents.
fn failure(verb: &str, error: &CredentialError) -> String {
    let why = match error {
        CredentialError::Denied => "the phone's key store is locked",
        CredentialError::Unsupported => "this system has no key store",
        _ => "the phone's key store failed",
    };
    format!("Could not {verb} the device key: {why}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_key_has_an_uncompressed_point_and_verifiable_signatures() {
        let key = DeviceKey::generate().unwrap();
        let point = key.public_point();
        assert_eq!(point.len(), 65, "an uncompressed P-256 point");
        assert_eq!(point[0], 0x04);
        let message = b"the transcript a handshake signs";
        let signature = key.sign(message).unwrap();
        assert_eq!(signature[0], 0x30, "a DER SEQUENCE");
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_ASN1, &point)
            .verify(message, &signature)
            .expect("the signature verifies against the public point");
        assert!(
            ring::signature::UnparsedPublicKey::new(
                &ring::signature::ECDSA_P256_SHA256_ASN1,
                &point
            )
            .verify(b"another message", &signature)
            .is_err()
        );
    }

    #[test]
    fn a_kept_key_comes_back_as_the_same_signer_and_can_be_discarded() {
        let keys = Keys::new(Credentials::memory());
        let key = DeviceKey::generate().unwrap();
        let id = key.key_id();
        assert_eq!(id.len(), 32);
        keys.save(&key).unwrap();
        let loaded = keys.load(&id).unwrap();
        assert_eq!(loaded.public_point(), key.public_point());
        let signature = loaded.sign(b"m").unwrap();
        ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_ASN1,
            key.public_point(),
        )
        .verify(b"m", &signature)
        .unwrap();
        keys.discard(&id).unwrap();
        assert!(keys.load(&id).err().unwrap().contains("Pair it again"));
        keys.discard(&id).unwrap();
    }

    #[test]
    fn every_enrollment_gets_its_own_key_and_tags_are_checked() {
        let a = DeviceKey::generate().unwrap();
        let b = DeviceKey::generate().unwrap();
        assert_ne!(a.key_id(), b.key_id());
        let keys = Keys::new(Credentials::memory());
        assert!(keys.load("not hex").is_err());
        assert!(keys.load("").is_err());
        assert!(DeviceKey::from_pkcs8(b"junk").is_err());
    }
}
