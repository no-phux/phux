//! Configured share folders (`[[share]]`).
//!
//! A folder is a name plus how a full join may use it. `joined` is the
//! access a positive full-join marker receives; `exclude` drops named
//! machines from that implicit grant. An explicit share credential is not
//! governed by either field. An empty list exposes nothing.

use serde::{Deserialize, Serialize};

/// How a full-joined machine may use one configured share.
///
/// The wire values are `rw`, `ro`, and `none`. The default is read-write.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum JoinedAccess {
    /// Read and write the folder.
    #[default]
    Rw,
    /// Read the folder.
    Ro,
    /// The folder is not part of the implicit full-join grant.
    #[serde(rename = "none")]
    None,
}

/// One configured share folder.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareConfigEntry {
    /// Share folder name: 1 to 64 bytes of `a-z`, `0-9`, and `-`.
    pub name: String,

    /// Access a full join receives on this folder. Default `rw`.
    #[serde(default)]
    pub joined: JoinedAccess,

    /// Satellite names that do not receive the implicit grant on this folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_defaults_to_rw_and_unknown_keys_fail_closed() {
        let entry: ShareConfigEntry =
            toml::from_str("name = \"notes\"\n").expect("a name is enough");
        assert_eq!(entry.joined, JoinedAccess::Rw);
        assert!(entry.exclude.is_empty());

        let narrowed: ShareConfigEntry =
            toml::from_str("name = \"notes\"\njoined = \"ro\"\nexclude = [\"sandbox\"]\n")
                .expect("ro and an exclude list parse");
        assert_eq!(narrowed.joined, JoinedAccess::Ro);
        assert_eq!(narrowed.exclude, ["sandbox"]);

        let closed: ShareConfigEntry =
            toml::from_str("name = \"notes\"\njoined = \"none\"\n").expect("none parses");
        assert_eq!(closed.joined, JoinedAccess::None);

        let err = toml::from_str::<ShareConfigEntry>("name = \"notes\"\nroot = \"/tmp\"\n")
            .expect_err("unknown share keys fail closed");
        assert!(err.to_string().contains("root"), "{err}");
    }
}
