//! Serde-backed preference values for settings whose wire shape predates
//! Rune's `FromPrefsValue` / `ToPrefsValue` traits.
//!
//! Rune's preferences used serde until its `json` feature moved to `rune_json`
//! and these traits. The shapes phux already writes are serde JSON, so keep
//! reading and writing the exact same values through the existing derives
//! instead of migrating preference files.

use rune::prefs::{FromPrefsValue, Prefs, PrefsError, ToPrefsValue};
use rune::rune_json::Value;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A serde-encoded preference value.
struct Json<T>(T);

impl<T: Serialize> ToPrefsValue for Json<T> {
    fn to_prefs_value(&self) -> Result<Value, String> {
        let value = serde_json::to_value(&self.0).map_err(|error| error.to_string())?;
        serde_json_to_rune(value)
    }
}

impl<T: DeserializeOwned> FromPrefsValue for Json<T> {
    fn from_prefs_value(value: &Value) -> Option<Self> {
        let value = rune_to_serde_json(value)?;
        serde_json::from_value(value).ok().map(Json)
    }
}

/// Read `key` as a serde JSON value, keeping the wire shape earlier phux
/// releases wrote.
pub(crate) fn get<T: DeserializeOwned>(prefs: &Prefs, key: &str) -> Option<T> {
    prefs.get::<Json<T>>(key).map(|value| value.0)
}

/// Write `value` under `key` with its serde JSON wire shape.
pub(crate) fn set<T: Serialize + ?Sized>(
    prefs: &mut Prefs,
    key: &str,
    value: &T,
) -> Result<(), PrefsError> {
    prefs.set(key, &Json(value))
}

/// Convert between `serde_json`'s and `rune_json`'s value trees without going
/// through text, preserving every JSON number kind.
fn serde_json_to_rune(value: serde_json::Value) -> Result<Value, String> {
    Ok(match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(value) => Value::Bool(value),
        serde_json::Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                Value::Int(value)
            } else if let Some(value) = number.as_u64() {
                Value::Uint(value)
            } else if let Some(value) = number.as_f64().filter(|value| value.is_finite()) {
                Value::Float(value)
            } else {
                return Err(format!("preference number is not finite JSON: {number}"));
            }
        }
        serde_json::Value::String(value) => Value::String(value),
        serde_json::Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(serde_json_to_rune)
                .collect::<Result<_, _>>()?,
        ),
        serde_json::Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(key, value)| Ok((key, serde_json_to_rune(value)?)))
                .collect::<Result<_, String>>()?,
        ),
    })
}

fn rune_to_serde_json(value: &Value) -> Option<serde_json::Value> {
    Some(match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(value) => serde_json::Value::Bool(*value),
        Value::Int(value) => serde_json::Value::Number(serde_json::Number::from(*value)),
        Value::Uint(value) => serde_json::Value::Number(serde_json::Number::from(*value)),
        Value::Float(value) => serde_json::Value::Number(serde_json::Number::from_f64(*value)?),
        Value::String(value) => serde_json::Value::String(value.clone()),
        Value::Array(values) => serde_json::Value::Array(
            values
                .iter()
                .map(rune_to_serde_json)
                .collect::<Option<_>>()?,
        ),
        Value::Object(entries) => {
            let mut map = serde_json::Map::with_capacity(entries.len());
            for (key, value) in entries {
                map.insert(key.clone(), rune_to_serde_json(value)?);
            }
            serde_json::Value::Object(map)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
    #[serde(rename_all = "kebab-case")]
    enum Choice {
        LeftOnly,
        Off,
    }

    #[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
    struct Stored {
        enabled: bool,
        label: String,
        scale: f32,
        choices: Vec<Choice>,
        missing: Option<u32>,
    }

    #[test]
    fn serde_values_keep_their_wire_shape() {
        let mut prefs = Prefs::memory();
        let value = Stored {
            enabled: true,
            label: "work".to_owned(),
            scale: 1.5,
            choices: vec![Choice::LeftOnly, Choice::Off],
            missing: None,
        };
        set(&mut prefs, "stored", &value).expect("stored");
        let raw = prefs.get::<Value>("stored").expect("raw value");
        assert_eq!(raw.get("enabled"), Some(&Value::Bool(true)));
        assert_eq!(raw.get("label").and_then(Value::as_str), Some("work"));
        assert_eq!(raw.get("scale").and_then(Value::as_f64), Some(1.5));
        assert_eq!(raw.get("missing"), Some(&Value::Null));
        assert_eq!(
            raw.get("choices").map(ToString::to_string).as_deref(),
            Some(r#"["left-only","off"]"#)
        );
        assert_eq!(get::<Stored>(&prefs, "stored"), Some(value));
    }

    #[test]
    fn integer_json_reads_into_a_float_field() {
        let mut prefs = Prefs::memory();
        prefs.set("number", &2_u32).expect("stored");
        assert_eq!(get::<f32>(&prefs, "number"), Some(2.0));
    }
}
