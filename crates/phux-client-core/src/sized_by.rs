//! The `phux.sized-by/v1` record: which client's view last set a Terminal's
//! grid size (`docs/building.md#who-sized-a-pane`).
//!
//! Server-owned, written whenever the sizing view changes and deleted when
//! that connection closes. Shared by the TUI and Rune so both format the
//! same owner label and letterbox note.

use phux_protocol::ids::ClientId;

/// The largest `phux.sized-by/v1` payload a reader accepts.
pub const MAX_SIZED_BY_BYTES: usize = 4 * 1024;

/// Which client's view currently sizes a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizedBy {
    /// Wire client id of the sizing connection.
    pub client: u64,
    /// App name from `HELLO`, without a trailing `/version` suffix.
    pub client_name: Option<String>,
    /// Platform word from `HELLO` (`ios`, `android`, `macos`, ...), if any.
    pub platform: Option<String>,
}

impl SizedBy {
    /// Decode a `phux.sized-by/v1` JSON payload; `None` when oversized or malformed.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_SIZED_BY_BYTES {
            return None;
        }
        let record: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let client = record["client"].as_u64()?;
        // `phux-rune/1.2.0` reads as `phux-rune`.
        let client_name = record["client_name"]
            .as_str()
            .map(|name| name.rsplit_once('/').map_or(name, |(app, _)| app))
            .map(clean)
            .filter(|name| !name.is_empty());
        let platform = record["platform"]
            .as_str()
            .map(clean)
            .filter(|word| !word.is_empty());
        Some(Self {
            client,
            client_name,
            platform,
        })
    }

    /// Whether this record names `own` (this connection).
    #[must_use]
    pub fn is_own(&self, own: Option<ClientId>) -> bool {
        own.is_some_and(|own| u64::from(own.get()) == self.client)
    }

    /// Human-readable owner phrase: `"phux-rune's phone"`, `"a Mac"`, or
    /// `"another client"`.
    #[must_use]
    pub fn owner_label(&self) -> String {
        let device = self.platform.as_deref().map(device_word);
        match (self.client_name.as_deref(), device) {
            (Some(name), Some(device)) => format!("{name}'s {device}"),
            (Some(name), None) => name.to_owned(),
            (None, Some(device)) => format!("a {device}"),
            (None, None) => "another client".to_owned(),
        }
    }

    /// `"Sized by NAME's phone"` (without the action hint).
    #[must_use]
    pub fn summary(&self) -> String {
        format!("Sized by {}", self.owner_label())
    }

    /// `"Sized by NAME's phone · Lock view size takes it back"`, for a
    /// text-only margin such as the TUI letterbox.
    #[must_use]
    pub fn letterbox_note(&self) -> String {
        format!("{} · Lock view size takes it back", self.summary())
    }
}

fn device_word(platform: &str) -> &str {
    match platform {
        "ios" | "android" => "phone",
        "ipados" => "tablet",
        "macos" => "Mac",
        "windows" => "PC",
        "linux" => "Linux machine",
        "web" => "browser",
        other => other,
    }
}

fn clean(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_owner_name_platform_and_hides_own_client() {
        let own = Some(ClientId::new(3));
        let Some(phone) =
            SizedBy::parse(br#"{"client":7,"client_name":"phux-rune/1.2.0","platform":"ios"}"#)
        else {
            panic!("phone record should parse");
        };
        assert!(!phone.is_own(own));
        assert_eq!(phone.summary(), "Sized by phux-rune's phone");
        assert_eq!(
            phone.letterbox_note(),
            "Sized by phux-rune's phone · Lock view size takes it back"
        );

        assert_eq!(
            SizedBy::parse(br#"{"client":7,"platform":"macos"}"#)
                .as_ref()
                .map(SizedBy::summary)
                .as_deref(),
            Some("Sized by a Mac")
        );
        assert_eq!(
            SizedBy::parse(br#"{"client":7}"#)
                .as_ref()
                .map(SizedBy::summary)
                .as_deref(),
            Some("Sized by another client")
        );

        let Some(mine) =
            SizedBy::parse(br#"{"client":3,"client_name":"phux-tui","platform":"macos"}"#)
        else {
            panic!("own client record should parse");
        };
        assert!(mine.is_own(own));
        assert!(!mine.is_own(None));
    }

    #[test]
    fn rejects_malformed_or_oversized_records_and_sanitizes_control_bytes() {
        assert_eq!(SizedBy::parse(b"not json"), None);
        assert_eq!(SizedBy::parse(br#"{"platform":"ios"}"#), None);
        let huge = format!(
            r#"{{"client":1,"client_name":"{}"}}"#,
            "x".repeat(MAX_SIZED_BY_BYTES)
        );
        assert_eq!(SizedBy::parse(huge.as_bytes()), None);
        assert_eq!(
            SizedBy::parse(
                b"{\"client\":2,\"client_name\":\"a\\u001b[2Jb/1.0\",\"platform\":\"\\n\"}",
            ),
            Some(SizedBy {
                client: 2,
                client_name: Some("a [2Jb".to_owned()),
                platform: None,
            })
        );
    }
}
