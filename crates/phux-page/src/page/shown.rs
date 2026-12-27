//! A page that has no address: its HTML was given to phux.
//!
//! The browser gets it at [`HERE`], which is nowhere, so that reloading, going
//! back and forms work as on any page. Unless whoever opened it said otherwise
//! it has no network. Its browser has no way out then ([`ALONE`]), whatever
//! the page tries it with. What is asked for the usual way is answered here,
//! so that a person can be told.

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde_json::{Value, json};

use crate::tools::Tools;

/// No name under `.invalid` ever is a computer's.
pub(crate) const HERE: &str = "https://document.invalid/";
/// Everything goes to a proxy, `localhost` too, and no name has an address, the
/// proxy's neither.
pub(crate) const ALONE: [&str; 3] = [
    "--proxy-server=https://nowhere.invalid:1",
    "--proxy-bypass-list=<-loopback>",
    "--host-resolver-rules=MAP * ~NOTFOUND",
];
/// What a browser without a way out says of any address.
pub(super) const NO_WAY: [&str; 2] = [
    "net::ERR_PROXY_CONNECTION_FAILED",
    "net::ERR_NAME_NOT_RESOLVED",
];
/// So many names of what it asked for are kept.
const MOST_ASKED: usize = 100;

#[derive(Debug)]
pub(super) struct Shown {
    pub(super) name: String,
    pub(super) html: Bytes,
    pub(super) has_network: bool,
    /// The computers that it asked for and did not get.
    pub(super) asked: BTreeSet<String>,
}

/// Whether that is the page that was given.
pub(super) fn is_here(url: &str) -> bool {
    url.starts_with(HERE)
}

impl Shown {
    /// Have the browser ask here before it asks elsewhere.
    pub(super) async fn begin(&self, tools: &Tools) -> Result<(), String> {
        let of = if self.has_network {
            // Nobody sees the browser ask whether a page may reach this
            // computer and those near it. Whoever gave the page said so, of it
            // and of no other. The names are those of several versions, and one
            // that knows none does not ask.
            for names in [
                &["localNetworkAccess"][..],
                &["localNetwork", "loopbackNetwork"],
            ] {
                let may = json!({"origin": HERE, "permissions": names});
                let _ = tools.ask("Browser.grantPermissions", may).await;
            }
            format!("{HERE}*")
        } else {
            // Nothing else says that a page wants a socket.
            tools.ask("Network.enable", json!({})).await?;
            "*".to_owned()
        };
        let all = json!({"patterns": [{"urlPattern": of}]});
        tools.ask("Fetch.enable", all).await.map(|_| ())
    }

    /// Answer what the browser asked for. `is_page` when it is for the page
    /// itself, and for no frame or picture in it.
    pub(super) fn answer(&mut self, tools: &Tools, about: &Value, is_page: bool) {
        let url = about["request"]["url"].as_str().unwrap_or_default();
        let request = &about["requestId"];
        if is_here(url) {
            let (code, html) = if is_page {
                (200, &self.html[..])
            } else {
                (404, &[][..])
            };
            let answer = json!({
                "requestId": request, "responseCode": code, "body": STANDARD.encode(html),
                "responseHeaders": [
                    {"name": "Content-Type", "value": "text/html; charset=utf-8"},
                    {"name": "Cache-Control", "value": "no-store"},
                ],
            });
            tools.say("Fetch.fulfillRequest", &answer);
        } else if !(url.starts_with("http:") || url.starts_with("https:")) {
            // It has that in itself, as `data:` and `blob:`.
            tools.say("Fetch.continueRequest", &json!({"requestId": request}));
        } else {
            self.wants(url);
            if is_page {
                // "No content" leaves the page that is there.
                let answer = json!({"requestId": request, "responseCode": 204});
                tools.say("Fetch.fulfillRequest", &answer);
            } else {
                let answer = json!({"requestId": request, "errorReason": "BlockedByClient"});
                tools.say("Fetch.failRequest", &answer);
            }
        }
    }

    pub(super) fn wants(&mut self, url: &str) {
        if self.asked.len() < MOST_ASKED {
            let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
            self.asked.insert(host.to_owned());
        }
    }

    /// What a person is told beside its name.
    pub(super) fn note(&self) -> String {
        if self.has_network {
            return String::new();
        }
        let Some(first) = self.asked.first() else {
            return "shown without network".to_owned();
        };
        let more = match self.asked.len() - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        format!("shown without network; it asked for {first}{more}")
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Bytes, Shown};

    #[test]
    fn a_person_is_told_what_a_page_asked_for() {
        let mut shown = Shown {
            name: String::new(),
            html: Bytes::new(),
            has_network: false,
            asked: BTreeSet::new(),
        };
        assert_eq!(shown.note(), "shown without network");
        shown.wants("https://me@cdn.example:8080/a.js?b");
        shown.wants("https://cdn.example:8080/b.js");
        let one = "shown without network; it asked for cdn.example:8080";
        assert_eq!(shown.note(), one);
        shown.wants("wss://other.example");
        assert_eq!(shown.note(), format!("{one} and 1 more"));
    }
}
