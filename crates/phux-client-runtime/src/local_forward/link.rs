//! Which web links name the machine they are printed on
//! (`docs/ssh.md#opening-links`): what a click on a pane from another machine
//! has to forward before it can open here.

use std::net::{Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

/// An `http` or `https` link to the machine that printed it.
///
/// Its host is `localhost`, a `*.localhost` name, `127.0.0.0/8`, `[::1]`, or
/// the wildcard `0.0.0.0` / `[::]` dev servers print for "every address".
/// Never one with a user name or password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackLink {
    url: Url,
    port: u16,
}

impl LoopbackLink {
    /// The loopback link `raw` spells, or `None` for anything else.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::from_url(Url::parse(raw).ok()?)
    }

    fn from_url(url: Url) -> Option<Self> {
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        if !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        if !url.host().is_some_and(|host| loopback(&host)) {
            return None;
        }
        let port = url.port_or_known_default()?;
        Some(Self { url, port })
    }

    /// The loopback link a sign-in at `raw` comes back to: the first
    /// redirect parameter ([`REDIRECTS`]) that is one, with its port written
    /// out. Any other query value is the page's business: `?q=` naming a
    /// local database is not a way back.
    #[must_use]
    pub fn callback_in(raw: &str) -> Option<Self> {
        let url = Url::parse(raw).ok()?;
        url.query_pairs().find_map(|(name, value)| {
            if !REDIRECTS
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
            {
                return None;
            }
            let back = Url::parse(&value).ok()?;
            back.port()?;
            // The sign-in sends the browser back to exactly this host, and
            // the forward listens on 127.0.0.1 and [::1] alone.
            if back.host().is_some_and(|host| reachable(&host).is_some()) {
                return None;
            }
            Self::from_url(back)
        })
    }

    /// The port the link reaches on its machine; the scheme's default when
    /// none is written.
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// The link as it reads.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    /// The link to open here once the port is forwarded to `local_port`:
    /// the same link with only the port changed, so a `*.localhost` name
    /// still reaches the dev server in the browser's `Host` header. Only
    /// the host the forward does not listen on changes: a wildcard address
    /// opens as `localhost` (browsers refuse to navigate to `0.0.0.0` or
    /// `[::]`), and another `127.x.y.z` as `127.0.0.1`.
    #[must_use]
    pub fn opened_at(&self, local_port: u16) -> String {
        let mut url = self.url.clone();
        if let Some(host) = url.host().and_then(|host| reachable(&host)) {
            // A web URL always takes a domain or address host.
            let _ = url.set_host(Some(host));
        }
        if local_port != self.port {
            // Only a URL with no host refuses a port, and this one has one.
            let _ = url.set_port(Some(local_port));
        }
        url.into()
    }
}

/// The host to open instead of `host`, when the forward does not listen on
/// it.
fn reachable(host: &Host<&str>) -> Option<&'static str> {
    match host {
        Host::Ipv4(ip) if ip.is_unspecified() => Some("localhost"),
        Host::Ipv6(ip) if ip.is_unspecified() => Some("localhost"),
        Host::Ipv4(ip) if *ip != Ipv4Addr::LOCALHOST => Some("127.0.0.1"),
        _ => None,
    }
}

/// The query parameters sign-ins name their way back in: OAuth's
/// `redirect_uri` and the spellings CLIs and identity providers use beside it.
pub const REDIRECTS: &[&str] = &[
    "redirect_uri",
    "redirectUri",
    "redirect_url",
    "redirectUrl",
    "redirect",
    "redirect_to",
    "callback",
    "callback_url",
    "callbackUrl",
    "return_to",
    "returnTo",
    "return_url",
    "returnUrl",
    "next",
    "continue",
];

/// Whether `host` is the machine that names it.
fn loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => localhost(name),
        Host::Ipv4(ip) => ip.is_loopback() || *ip == Ipv4Addr::UNSPECIFIED,
        Host::Ipv6(ip) => *ip == Ipv6Addr::LOCALHOST || *ip == Ipv6Addr::UNSPECIFIED,
    }
}

/// `localhost` or a name under it (RFC 6761), already lowercased and in
/// punycode by the parser.
fn localhost(name: &str) -> bool {
    if name == "localhost" {
        return true;
    }
    name.strip_suffix(".localhost")
        .is_some_and(|labels| labels.split('.').all(|label| !label.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::LoopbackLink;

    fn port(raw: &str) -> Option<u16> {
        LoopbackLink::parse(raw).map(|link| link.port())
    }

    #[test]
    fn only_web_links_to_this_machine_are_loopback() {
        for (raw, expected) in [
            ("http://localhost:5173/", 5173),
            ("http://LOCALHOST:5173", 5173),
            ("https://localhost", 443),
            ("http://localhost", 80),
            ("http://app.localhost:3000/", 3000),
            ("http://a.b.localhost:3000/", 3000),
            ("http://127.0.0.1:8000/", 8000),
            ("http://127.1.2.3:8000/", 8000),
            ("http://0x7f.1:9/", 9),
            ("http://[::1]:3000/", 3000),
            ("http://0.0.0.0:8000/", 8000),
            ("http://[::]:8000/", 8000),
            // An IDN label under .localhost is still this machine.
            ("http://ü.localhost:3000/", 3000),
        ] {
            assert_eq!(port(raw), Some(expected), "{raw}");
        }
        for raw in [
            "",
            "localhost:3000",
            "ftp://localhost:21/",
            "ws://localhost:3000/",
            "file:///tmp/x",
            "https://example.com/",
            "http://localhost.example.com:3000/",
            "http://notlocalhost:3000/",
            "http://localhost.:3000/",
            "http://.localhost:3000/",
            "http://a..localhost:3000/",
            "http://128.0.0.1/",
            "http://[::2]:3000/",
            "http://[::ffff:127.0.0.1]:3000/",
            "http://user@localhost:3000/",
            "http://user:pw@localhost:3000/",
            "http://:pw@localhost:3000/",
            "http://evil.example@localhost:3000/",
        ] {
            assert_eq!(port(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn opening_changes_only_the_port() {
        let at = |raw: &str, local| LoopbackLink::parse(raw).expect(raw).opened_at(local);
        assert_eq!(
            at("http://localhost:5173/a/b?q=1&r=%20#frag", 5173),
            "http://localhost:5173/a/b?q=1&r=%20#frag"
        );
        assert_eq!(
            at("http://localhost:5173/a/b?q=1#frag", 49152),
            "http://localhost:49152/a/b?q=1#frag"
        );
        assert_eq!(
            at("http://app.localhost:3000/x", 3001),
            "http://app.localhost:3001/x"
        );
        assert_eq!(at("http://[::1]:3000/", 3001), "http://[::1]:3001/");
        assert_eq!(at("https://127.0.0.1/", 8443), "https://127.0.0.1:8443/");
        assert_eq!(at("http://localhost/", 80), "http://localhost/");
        assert_eq!(at("http://localhost/", 8080), "http://localhost:8080/");
        assert_eq!(
            at("http://xn--tda.localhost:3000/", 3000),
            "http://xn--tda.localhost:3000/"
        );
        assert_eq!(at("http://0.0.0.0:8000/x", 8000), "http://localhost:8000/x");
        assert_eq!(at("http://[::]:8000/", 9000), "http://localhost:9000/");
        // The forward listens on 127.0.0.1, not the rest of 127/8.
        assert_eq!(
            at("http://127.1.2.3:8000/x", 8000),
            "http://127.0.0.1:8000/x"
        );
    }

    #[test]
    fn a_sign_in_names_the_loopback_callback_it_comes_back_to() {
        let back = |raw| LoopbackLink::callback_in(raw).map(|link| link.port());
        assert_eq!(
            back("https://id.example/auth?client=x&redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F"),
            Some(8085)
        );
        assert_eq!(
            back("https://id.example/?redirect=http://127.0.0.1:1455/cb"),
            Some(1455)
        );
        assert_eq!(
            back("https://id.example/?Callback=http://[::1]:9/cb"),
            Some(9)
        );
        assert_eq!(
            back("https://id.example/?return_to=http://app.localhost:7/"),
            Some(7)
        );
        assert_eq!(
            back("https://id.example/?redirect_uri=https://a.example:8085/"),
            None
        );
        assert_eq!(
            back("https://id.example/?redirect_uri=http://localhost/"),
            None
        );
        assert_eq!(
            back("https://id.example/?redirect_uri=http://me@localhost:9/"),
            None
        );
        assert_eq!(
            back("https://id.example/?redirectUri=http://localhost:8085/"),
            Some(8085)
        );
        assert_eq!(
            back("https://id.example/?next=http://localhost:3000/"),
            Some(3000)
        );
        // Sent back to an address the forward does not listen on.
        assert_eq!(
            back("https://id.example/?redirect=http://127.0.0.5:9/"),
            None
        );
        assert_eq!(back("https://id.example/?redirect=http://0.0.0.0:9/"), None);
        // Only a way back counts: a local database in a search is not one.
        assert_eq!(
            back("https://search.example/?q=http://localhost:6379"),
            None
        );
        assert_eq!(back("https://id.example/?r=http://127.0.0.1:1455/cb"), None);
        assert_eq!(back("http://localhost:3000/"), None);
    }
}
