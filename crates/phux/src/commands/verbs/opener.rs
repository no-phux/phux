//! Who opens an address or a file's content on a server.
//!
//! The server says it of each creator (`CREATORS_READ`), and only the one that
//! counts has it there. No creator is known here by its name, but for servers
//! from before they said so ([`before`]).

use phux_client::blocks::{LinkError, opening};
use phux_client_core::blocks::Opening;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::open::{Address, HTML, Named, Opens};

use super::{EXIT_FAILURE, Refusal, Server, codes};
use crate::commands::config::builtin_that_opens;

/// What is to be opened.
#[derive(Debug, Clone, Copy)]
pub(super) enum What<'a> {
    Address(&'a str),
    /// Something of that format, which is given to it once it is there.
    Content {
        name: &'a str,
        format: &'a str,
    },
}

impl What<'_> {
    /// The scheme of an address. People leave out that of the web.
    fn scheme(url: &str) -> String {
        let scheme = url.split_once("://").map(|(scheme, _)| scheme.trim());
        scheme.unwrap_or("https").to_ascii_lowercase()
    }

    fn is_opened_by(self, opens: &Opens) -> bool {
        match self {
            Self::Address(url) => opens.schemes.contains(&Self::scheme(url)),
            Self::Content { format, .. } => opens.formats.iter().any(|one| one == format),
        }
    }

    fn by(self, creator: &str, flavor: &str) -> Result<Opening, LinkError> {
        match self {
            Self::Address(url) => {
                let url = url.to_owned();
                opening(creator, flavor, &Address { url })
            }
            Self::Content { name, format } => {
                let name = name.to_owned();
                let network = format == HTML;
                opening(creator, flavor, &Named { name, network })
            }
        }
    }

    fn by_nobody(self) -> Refusal {
        let what = match self {
            Self::Address(url) => {
                format!("{} addresses", crate::output::quoted(Self::scheme(url)))
            }
            Self::Content { format, .. } => format.split(';').next().unwrap_or(format).to_owned(),
        };
        let ours = builtin_that_opens(|opens| self.is_opened_by(opens));
        let remedy = ours.map_or_else(
            || "a plugin can (`[[creators]]` in its manifest)".to_owned(),
            |name| {
                format!(
                    "the plugin `{name}` does, which is off: `phux plugin enable {name}` where \
                     the server runs"
                )
            },
        );
        let why = format!("nothing here opens {what}");
        Refusal::new(codes::CLI_ERROR, why, &remedy, EXIT_FAILURE)
    }
}

/// Whoever counts for it among `creators`.
fn opener<'a>(
    creators: &'a [wire::Kept<wire::CreatorLine>],
    what: What<'_>,
) -> Option<(&'a str, &'a str)> {
    let all = creators.iter();
    let mut all = all.flat_map(|line| line.opens.iter().map(|opens| (line.name.as_str(), opens)));
    let (name, opens) = all.find(|(_, opens)| what.is_opened_by(opens))?;
    Some((name, opens.flavor.as_str()))
}

impl Server {
    /// The tile that is made for it.
    pub(super) async fn opening(&mut self, what: What<'_>) -> Result<Opening, Refusal> {
        let creators = self.link.creators().await?;
        if let Some((creator, flavor)) = opener(&creators, what) {
            return Ok(what.by(creator, flavor)?);
        }
        if creators.iter().all(|line| line.opens.is_empty()) {
            return Ok(before::made_for(what)?);
        }
        Err(what.by_nobody())
    }
}

/// How it was before servers said who opens what: one creator had it all.
pub(super) mod before {
    use phux_client::blocks::{LinkError, opening};
    use phux_client_core::blocks::Opening;
    use phux_protocol::v2::FlavorRef;
    use phux_protocol::v2::host::open::{HTML, HTML_ALONE};
    use serde_json::json;

    use super::What;

    const CREATOR: &str = "sh.phux.page";
    const PAGE: &str = "page";
    const DOCUMENT: &str = "document";

    pub(super) fn made_for(what: What<'_>) -> Result<Opening, LinkError> {
        match what {
            What::Address(url) => opening(CREATOR, PAGE, &json!({"url": url})),
            What::Content { name, format } if [HTML, HTML_ALONE].contains(&format) => {
                let options = json!({"shown": name, "network": format == HTML});
                opening(CREATOR, PAGE, &options)
            }
            What::Content { name, .. } => opening(CREATOR, DOCUMENT, &json!({"name": name})),
        }
    }

    /// Whether a tile is one of `now`, by its name of then. One that ran through
    /// an upgrade of the server has that until it ends.
    pub(in super::super) fn is_of(tile: &FlavorRef, now: &FlavorRef) -> bool {
        tile == now
            || tile.creator.as_str() == CREATOR
                && tile.flavor.as_str() == DOCUMENT
                && now.flavor.as_str() == DOCUMENT
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn lines(all: Value) -> Vec<wire::Kept<wire::CreatorLine>> {
        serde_json::from_value(all).unwrap_or_default()
    }

    fn line(name: &str, opens: &Value) -> Value {
        json!({"name": name, "declared": null, "down": null, "blocks": 0, "opens": opens})
    }

    #[test]
    fn whoever_the_server_says_opens_it() {
        let all = lines(json!([
            line(
                "acme.web",
                &json!([{"flavor": "site", "schemes": ["https"]}])
            ),
            line(
                "a.b",
                &json!([
                    {"flavor": "text", "formats": ["text/plain"]},
                    {"flavor": "page", "schemes": ["http"], "formats": [HTML]},
                ])
            ),
        ]));
        let by = |what| opener(&all, what);
        assert_eq!(by(What::Address("a.b/c")), Some(("acme.web", "site")));
        assert_eq!(by(What::Address("HTTP://a.b")), Some(("a.b", "page")));
        assert_eq!(by(What::Address("gemini://a.b")), None);
        let content = |format| What::Content { name: "x", format };
        assert_eq!(by(content("text/plain")), Some(("a.b", "text")));
        assert_eq!(by(content("image/png")), None);
    }

    #[test]
    fn what_nobody_opens_is_said_with_the_plugin_that_would() {
        let no = What::Address("a.b").by_nobody().err;
        assert!(no.message.contains("nothing here opens") && no.message.contains("https"));
        assert!(
            no.remedy.contains("`phux plugin enable browser`"),
            "{}",
            no.remedy
        );
        let no = What::Address("gemini://a.b").by_nobody().err;
        assert!(!no.remedy.contains("enable"), "{}", no.remedy);
    }
}
