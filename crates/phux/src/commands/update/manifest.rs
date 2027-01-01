//! The channel's manifest, with the signature that belongs to it.
//!
//! A publish replaces the two files one after the other, and GitHub serves the old ones for up to a
//! minute more. Read in that minute, they need not belong together, and the manifest may name the
//! new CLI beside the app from before.

use jiff::{SignedDuration, Timestamp};
use phux_client_runtime::release::{Channel, signature::verify_manifest};

use super::progress::Phase;
use super::signature::trust_manifest;
use super::{UpdateEnv, UpdateError};

/// A manifest younger than this can be one half of a publish that still goes on.
const PUBLISHING: SignedDuration = SignedDuration::from_mins(10);

/// `channel`'s manifest. When its signature does not fit, both are read anew, past the caches, for as
/// long as the channel may be in the middle of a publish. After that nothing is installed. One that
/// is older and still does not fit is for [`trust_manifest`] to judge.
pub(super) fn trusted(env: &UpdateEnv<'_>, channel: Channel) -> Result<String, UpdateError> {
    let mut attempt = 0;
    // Between the old file and the new one there may be none.
    let (mut body, mut signature, mut failed) = match env.releases.manifest(channel) {
        Ok(body) => (body, env.releases.manifest_signature(channel), None),
        Err(away @ UpdateError::Publishing(_)) => (String::new(), Ok(String::new()), Some(away)),
        Err(why) => return Err(why),
    };
    while !fits(env, &body, &signature) {
        // The first reading anew comes at once and is not worth a word.
        if attempt > 0 {
            (env.progress)(Phase::Publishing(channel));
        }
        let Some(read) = env.releases.manifest_anew(channel, attempt) else {
            // What was read first may be the one from before the publish.
            if let Some(why) = failed {
                return Err(why);
            }
            if is_new(&body, Timestamp::now()) {
                return Err(publishing(channel));
            }
            break;
        };
        attempt += 1;
        let (fresh, minisig) = match read {
            Ok(read) => read,
            Err(why) => {
                failed.get_or_insert(why);
                continue;
            }
        };
        (body, signature, failed) = (fresh, Ok(minisig), None);
        if !fits(env, &body, &signature) && !is_new(&body, Timestamp::now()) {
            break;
        }
    }
    trust_manifest(channel, &body, signature, env.release_keys)?;
    Ok(body)
}

/// Whether there is nothing to wait for: they belong together, or no signature could be read.
fn fits(env: &UpdateEnv<'_>, body: &str, signature: &Result<String, UpdateError>) -> bool {
    signature.as_ref().map_or(true, |minisig| {
        verify_manifest(body.as_bytes(), minisig.as_bytes(), env.release_keys).is_ok()
    })
}

fn is_new(body: &str, now: Timestamp) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|manifest| manifest["generated_at"].as_str()?.parse::<Timestamp>().ok())
        .is_some_and(|made| now.duration_since(made).abs() < PUBLISHING)
}

fn publishing(channel: Channel) -> UpdateError {
    UpdateError::Publishing(format!(
        "the {} channel is being published just now; nothing was changed",
        channel.as_str()
    ))
}
