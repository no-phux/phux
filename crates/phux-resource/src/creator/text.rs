//! How contract values are written in a text message, for the types whose
//! own form is not text.

use std::path::{Path, PathBuf};

use phux_core::block::Opaque;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::wire::frame::ControlClass;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub(super) mod base64 {
    use ::base64::Engine as _;
    use ::base64::engine::general_purpose::STANDARD;
    use bytes::Bytes;

    use super::*;

    pub(crate) fn serialize<S: Serializer>(bytes: &Bytes, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Bytes, D::Error> {
        let text = String::deserialize(d)?;
        STANDARD
            .decode(text)
            .map(Into::into)
            .map_err(D::Error::custom)
    }
}

/// [`Opaque`] as its format and its bytes in base64.
pub(super) mod opaque {
    use super::*;

    #[derive(Serialize, Deserialize)]
    pub(super) struct Text {
        format: Box<str>,
        #[serde(with = "super::base64")]
        bytes: bytes::Bytes,
    }

    impl From<&Opaque> for Text {
        fn from(value: &Opaque) -> Self {
            Self {
                format: value.format.clone(),
                bytes: value.bytes.clone(),
            }
        }
    }

    impl From<Text> for Opaque {
        fn from(text: Text) -> Self {
            Self {
                format: text.format,
                bytes: text.bytes,
            }
        }
    }

    pub(crate) fn serialize<S: Serializer>(value: &Opaque, s: S) -> Result<S::Ok, S::Error> {
        Text::from(value).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Opaque, D::Error> {
        Text::deserialize(d).map(Into::into)
    }
}

pub(super) mod opaque_or_none {
    use super::*;

    #[expect(clippy::ref_option, reason = "serde passes the field by reference")]
    pub(crate) fn serialize<S: Serializer>(
        value: &Option<Opaque>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_ref().map(opaque::Text::from).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Opaque>, D::Error> {
        Option::<opaque::Text>::deserialize(d).map(|text| text.map(Into::into))
    }
}

/// A directory. One that is not UTF-8 is left out: it is only ever a hint,
/// and text cannot carry it.
pub(super) mod directory {
    use super::*;

    #[expect(clippy::ref_option, reason = "serde passes the field by reference")]
    pub(crate) fn serialize<S: Serializer>(
        value: &Option<PathBuf>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_deref().and_then(Path::to_str).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Option::<PathBuf>::deserialize(d)
    }
}

/// Verbs by their lowercase names. An unknown one is an error: leaving it
/// out would ask for less permission than the author wrote.
pub(super) mod verbs {
    use super::*;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes the field by reference"
    )]
    pub(crate) fn serialize<S: Serializer>(verbs: &Verbs, s: S) -> Result<S::Ok, S::Error> {
        let names = verbs.iter().map(|verb| verb.name().to_ascii_lowercase());
        s.collect_seq(names)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Verbs, D::Error> {
        let mut verbs = Verbs::EMPTY;
        for name in Vec::<String>::deserialize(d)? {
            let verb = Verb::ALL
                .into_iter()
                .find(|verb| verb.name().eq_ignore_ascii_case(&name))
                .ok_or_else(|| D::Error::custom(format!("unknown permission {name:?}")))?;
            verbs = verbs.union(Verbs::of(&[verb]));
        }
        Ok(verbs)
    }
}

pub(super) mod class {
    use super::*;

    #[expect(
        clippy::ref_option,
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes the field by reference"
    )]
    pub(crate) fn serialize<S: Serializer>(
        class: &Option<ControlClass>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        class.map(ControlClass::name).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<ControlClass>, D::Error> {
        let Some(name) = Option::<String>::deserialize(d)? else {
            return Ok(None);
        };
        let class = ControlClass::parse(&name);
        class
            .map(Some)
            .ok_or_else(|| D::Error::custom(format!("unknown control class {name:?}")))
    }
}

/// The members of `given` that `read` has no place for, by path. `read` is
/// what this build understood of `given`, written out again.
pub(super) fn ignored(given: &Value, read: &Value) -> Vec<String> {
    let mut out = Vec::new();
    collect_ignored(given, read, "", &mut out);
    out
}

fn collect_ignored(given: &Value, read: &Value, at: &str, out: &mut Vec<String>) {
    match (given, read) {
        (Value::Object(given), Value::Object(read)) => {
            for (name, member) in given.iter().filter(|(_, member)| !member.is_null()) {
                let at = join(at, name);
                match read.get(name) {
                    Some(read) => collect_ignored(member, read, &at, out),
                    None => out.push(at),
                }
            }
        }
        (Value::Array(given), Value::Array(read)) => {
            for (n, (member, read)) in given.iter().zip(read).enumerate() {
                collect_ignored(member, read, &join(at, &n.to_string()), out);
            }
        }
        _ => {}
    }
}

pub(super) fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        return name.to_owned();
    }
    format!("{at}.{name}")
}
