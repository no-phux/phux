//! Only the native activity calls JNI. The page sees a stream of protocol frames.
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass},
    sys::jbyteArray,
};
use phux_client_runtime::{
    Target,
    connection::{Way, WayError},
    enroll::{DeviceSigner, enroll_target_blocking, pairing_code},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

// Compile the phones' common trust policy without linking either UI.
#[path = "../../ios/bridge/src"]
mod phone {
    mod pairing;
    use super::*;
    fn config(value: &Value) -> Option<pairing::Configuration> {
        serde_json::from_value(value["configuration"].clone()).ok()
    }
    pub fn enrollment(value: &Value) -> Option<Target> {
        config(value)?.enrollment_target().ok()
    }
    pub fn authenticated(value: &Value) -> Option<Target> {
        let key = Key::read(value)?;
        let fields = &value["configuration"];
        if fields["key_id"].as_str()? != key.id() || fields["chain_pem"].as_str()?.is_empty() {
            return None;
        }
        config(value)?.target_with_identity(Some(key)).ok()
    }
    pub fn parse(link: &str) -> Result<serde_json::Value, String> {
        pairing::parse_pairing_invite(link)
    }
}

struct Key(rcgen::KeyPair);

impl DeviceSigner for Key {
    fn public_point(&self) -> Vec<u8> {
        rcgen::PublicKeyData::der_bytes(&self.0).to_vec()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        rcgen::SigningKey::sign(&self.0, message).map_err(|_| "Signing failed".into())
    }
}

impl Key {
    fn id(&self) -> String {
        Sha256::digest(self.public_point())[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn read(value: &Value) -> Option<Arc<Self>> {
        let der = STANDARD.decode(value["key"].as_str()?).ok()?;
        let key = rcgen::KeyPair::try_from(der.as_slice()).ok()?;
        key.is_compatible(&rcgen::PKCS_ECDSA_P256_SHA256)
            .then(|| Arc::new(Self(key)))
    }
}

fn prepare(link: &[u8]) -> Option<Value> {
    let mut invite = phone::parse(std::str::from_utf8(link).ok()?).ok()?;
    let key = Key(rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).ok()?);
    invite["code"] = json!(pairing_code(invite["ticket"].as_str()?, &key).ok()?);
    invite["key"] = json!(STANDARD.encode(key.0.serialize_der()));
    Some(invite)
}

fn enroll(input: &[u8]) -> Option<Value> {
    let invite: Value = serde_json::from_slice(input).ok()?;
    let key = Key::read(&invite)?;
    let target = phone::enrollment(&invite)?;
    let ticket = invite["ticket"].as_str()?;
    let issued = enroll_target_blocking(&target, ticket, key.clone()).ok()?;
    let mut config = invite["configuration"].clone();
    config["chain_pem"] = json!(issued.chain_pem);
    config["key_id"] = json!(key.id());
    config["name"] = invite["name"].clone();
    let saved = json!({"configuration": config, "key": invite["key"]});
    phone::authenticated(&saved)?;
    Some(saved)
}

/// What a refused phone is told in place of the first frame, as on iOS. The
/// Blood client reads it as a line, and `Session.java` knows it by its start.
const REFUSED: &[u8] = b"refused The server refused this phone. Pair it again.\n";

/// The frames pass both ways until one side ends. QUIC refuses a pairing only
/// after the stream is open, so a refusal can come here.
async fn relay(local: &mut Way, remote: &mut Way) {
    let mut answered = false;
    let refused = loop {
        let sent = tokio::select! {
            frame = local.next() => {
                let Ok(Some(frame)) = frame else { return };
                remote.queue(frame);
                remote.flush().await
            }
            frame = remote.next() => match frame {
                Ok(Some(frame)) => {
                    answered = true;
                    local.queue(frame);
                    if local.flush().await.is_err() { return }
                    Ok(())
                }
                Ok(None) => return,
                Err(why) => Err(why),
            },
        };
        if let Err(why) = sent {
            break !answered && matches!(why, WayError::Refused(_));
        }
    };
    if refused {
        local.queue(REFUSED.into());
        if local.flush().await.is_ok() {
            // Hung up on now, a client that still sends would call it lost.
            while let Ok(Some(_)) = local.next().await {}
        }
    }
}

// Return only once the authenticated dial succeeded, or to say that it was
// refused or that the computer is up without its phux. Closing the descriptor
// ends this connection and drops its runtime, including pending reads.
fn connect(input: &[u8], workspace: bool) -> Option<UnixStream> {
    dial(
        &phone::authenticated(&serde_json::from_slice(input).ok()?)?,
        workspace,
    )
}

fn dial(target: &Target, workspace: bool) -> Option<UnixStream> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let mut remote = match runtime.block_on(Way::dial(target, Duration::from_secs(15))) {
        Ok(remote) => remote,
        Err(WayError::Refused(_)) => return only(REFUSED).ok(),
        Err(why) => return no_way(&why, workspace),
    };
    let (ours, local) = bridge(workspace).ok()?;
    std::thread::Builder::new()
        .name("phone-way".into())
        .spawn(move || {
            runtime.block_on(async {
                if let Ok(local) = tokio::net::UnixStream::from_std(local) {
                    relay(&mut Way::unix(local), &mut remote).await;
                }
                // Else the server learns of it only by its idle timeout.
                let _ = tokio::time::timeout(Duration::from_secs(2), remote.shutdown()).await;
            });
        })
        .ok()?;
    Some(ours)
}

/// Says that only phux is silent there. For another failure, or without the
/// native workspace, view.c and `Session.java` have their own words.
fn no_way(why: &WayError, workspace: bool) -> Option<UnixStream> {
    let said = why.only_phux_is_silent().filter(|_| workspace)?;
    only(format!("lost {said}\n").as_bytes()).ok()
}

/// A way with this line and nothing after it.
fn only(line: &[u8]) -> std::io::Result<UnixStream> {
    let (ours, mut local) = UnixStream::pair()?;
    std::io::Write::write_all(&mut local, line)?;
    Ok(ours)
}

fn bridge(workspace: bool) -> std::io::Result<(UnixStream, UnixStream)> {
    let (ours, mut local) = UnixStream::pair()?;
    // desk.line.Server.hear_way consumes a status line before the frames.
    // The WebView bridge starts directly with a frame length.
    if workspace {
        std::io::Write::write_all(&mut local, b"\n")?;
    }
    local.set_nonblocking(true)?;
    Ok((ours, local))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_phux_phone_PhoneActivity_pair(
    env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
    confirmed: jni::sys::jboolean,
) -> jbyteArray {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let input = env.convert_byte_array(bytes).ok()?;
        let result = if confirmed == 0 {
            prepare(&input)
        } else {
            enroll(&input)
        }?;
        let output = serde_json::to_vec(&result).ok()?;
        Some(env.byte_array_from_slice(&output).ok()?.into_raw())
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_phux_phone_PhoneActivity_dial(
    env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
    workspace: jni::sys::jboolean,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        connect(&env.convert_byte_array(bytes).ok()?, workspace != 0)
    }))
    .ok()
    .flatten()
    .map_or(-1, IntoRawFd::into_raw_fd)
}

#[cfg(test)]
mod tests;
