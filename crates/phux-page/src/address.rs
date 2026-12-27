//! Where a page may go: `http`, `https` and the empty page.
//!
//! Who types into a page need not be who runs the browser. A file or a page of
//! the browser itself would show them more of this computer than a web page.
//! What a page or a redirect asks for never comes by here, so the browser has
//! the same rule in its profile ([`RULE`]).

/// The rule as the browser's settings have it. It holds for every page, frame
/// and new window. `*` alone leaves out `chrome:`. Calls from browser to browser
/// take the way that everything else takes. What a page makes itself,
/// as `blob:` and `srcdoc`, is that page still.
pub(crate) const RULE: &str = r#"{"policy":{"url_blocklist":["*","chrome://*"],"url_allowlist":["http://*","https://*"]},"webrtc":{"ip_handling_policy":"disable_non_proxied_udp"}}"#;
/// Where nothing with that rule goes.
pub(crate) const FORBIDDEN: &str = "file:///";
/// What the browser says then.
pub(crate) const HELD: &str = "net::ERR_BLOCKED_BY_ADMINISTRATOR";

pub(crate) const EMPTY: &str = "about:blank";
/// Said without `//` they are not taken for the name of a computer.
const OTHERS: [&str; 7] = [
    "about",
    "blob",
    "chrome",
    "data",
    "file",
    "javascript",
    "view-source",
];

/// What a person means by an address.
pub(crate) fn address(said: &str) -> Result<String, String> {
    let said = said.trim();
    if said.is_empty() || said.eq_ignore_ascii_case(EMPTY) {
        return Ok(EMPTY.to_owned());
    }
    let (scheme, rest) = said.split_once(':').unwrap_or_default();
    if scheme.contains(['/', '?', '#']) {
        return Ok(web(said));
    }
    let scheme = scheme.to_ascii_lowercase();
    if matches!(&*scheme, "http" | "https") && rest.starts_with("//") {
        return Ok(format!("{scheme}:{rest}"));
    }
    if rest.starts_with("//") || OTHERS.contains(&&*scheme) {
        return Err("a page goes to http and https addresses only".to_owned());
    }
    Ok(web(said))
}

/// Whether a page may be asked to go there again.
pub(crate) fn is_web(url: &str) -> bool {
    url == EMPTY || url.starts_with("http://") || url.starts_with("https://")
}

fn web(said: &str) -> String {
    let host = said.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let is_near = name == "localhost"
        || name.ends_with(".localhost")
        || name
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok();
    format!("{}://{said}", if is_near { "http" } else { "https" })
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_may_leave_out_how() {
        let all = [
            ("phux.sh/docs", "https://phux.sh/docs"),
            ("phux.sh/a?b=c://d", "https://phux.sh/a?b=c://d"),
            ("localhost:3000", "http://localhost:3000"),
            ("127.0.0.1:8080/a", "http://127.0.0.1:8080/a"),
            ("[::1]:80", "http://[::1]:80"),
            ("http://a.b", "http://a.b"),
            (" HTTPS://a.b", "https://a.b"),
            ("about:blank", "about:blank"),
            ("", "about:blank"),
        ];
        for (said, meant) in all {
            assert_eq!(address(said).as_deref(), Ok(meant));
        }
    }

    #[test]
    fn a_page_goes_to_the_web_and_nowhere_else() {
        for said in [
            "file:///etc/hosts",
            "FILE:///etc/hosts",
            "file:/etc/hosts",
            "chrome://settings",
            "devtools://devtools/bundled/inspector.html",
            "view-source:http://a.b",
            "data:text/html,a",
            "javascript:alert(1)",
            "blob:http://a.b/1",
            "about:version",
            "ftp://a.b",
        ] {
            assert!(address(said).is_err(), "{said}");
        }
    }
}
