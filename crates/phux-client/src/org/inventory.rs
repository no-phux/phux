/// Display names for the keys one output lists, written `^ab12cd`.
///
/// Each is the key's shortest prefix that no other listed key shares, at
/// least six base32 digits ([`phux_core::Key16::short`]). Session and
/// resource keys share one namespace.
#[derive(Debug, Clone, Default)]
pub struct KeyNames {
    keys: Vec<phux_core::ResourceKey>,
}

impl KeyNames {
    /// Names unique among `keys` (raw key bytes).
    #[must_use]
    pub fn new(keys: impl IntoIterator<Item = [u8; 16]>) -> Self {
        Self {
            keys: keys
                .into_iter()
                .map(phux_core::ResourceKey::from_bytes)
                .collect(),
        }
    }

    /// `^` and the shortest unique prefix of `key`'s text.
    #[must_use]
    pub fn display(&self, key: [u8; 16]) -> String {
        use phux_core::Key16 as _;
        format!(
            "^{}",
            phux_core::ResourceKey::from_bytes(key).short(self.keys.iter())
        )
    }
}
