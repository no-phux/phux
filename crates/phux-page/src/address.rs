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

/// An address as everyone in the session may read it. Who it is of and what
/// comes after its path may let somebody in, so `…` stands for them.
pub(crate) fn outward(url: &str) -> String {
    let begins = |c: char| matches!(c, '/' | '\\') || c.is_whitespace();
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = path.split_once("://").unwrap_or(("", path));
    let rest = rest.trim_start_matches(begins);
    let host = rest.split(begins).next().unwrap_or_default();
    let user = host.rfind('@').map_or(0, |at| at + 1);
    let rest = &rest[user..];
    let between = if scheme.is_empty() { "" } else { "://" };
    let left_out = if user > 0 || path.len() < url.len() {
        "…"
    } else {
        ""
    };
    format!("{scheme}{between}{rest}{left_out}")
}

/// Whether `title` is only what the browser calls a page without a title: its
/// address, more or less as it was written.
pub(crate) fn is_address(title: &str, url: &str) -> bool {
    let after = |text: &str| {
        text.split_once("://")
            .map_or(0, |(scheme, _)| scheme.len() + 3)
    };
    let (said, rest) = (&title[after(title)..], &url[after(url)..]);
    let ends = ['/', '?', '#', ':'];
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    if name.is_empty() {
        return false;
    }
    let as_it_is = said
        .strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(ends));
    // The browser writes such a name in its own letters.
    let first = said.split(ends).next().unwrap_or_default();
    let in_letters = name.contains("xn--") && first.contains('.') && !first.contains(' ');
    as_it_is || in_letters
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
    use super::{address, is_address, outward};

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
    fn what_may_let_somebody_in_is_left_out() {
        for (whole, said) in [
            ("https://a.b/c", "https://a.b/c"),
            ("a.b", "a.b"),
            ("", ""),
            ("about:blank", "about:blank"),
            ("http://[::1]:80/a@b", "http://[::1]:80/a@b"),
            ("https://a.b/c?key=1", "https://a.b/c…"),
            ("https://a.b/#key", "https://a.b/…"),
            ("https://me:key@a.b:1/c", "https://a.b:1/c…"),
            ("https://me@key@a.b", "https://a.b…"),
            ("me:key@a.b?c", "a.b…"),
            ("https:///me:key@a.b", "https://a.b…"),
            ("https://me:key@a.b\\c", "https://a.b\\c…"),
            ("a.b?to=https://me@c.d", "a.b…"),
        ] {
            assert_eq!(outward(whole), said, "{whole}");
        }
    }

    #[test]
    fn an_address_is_no_title() {
        let url = "https://me:key@a.b:8080/c?key=1";
        for title in ["a.b:8080/c?key=1", "https://a.b:8080/c?key=1", "a.b"] {
            assert!(is_address(title, url), "{title}");
        }
        for title in ["", "a.bc", "Welcome to a.b", "a.b, a shop", "key"] {
            assert!(!is_address(title, url), "{title}");
        }
        assert!(is_address("[::1]:80/a?b", "http://[::1]:80/a?b"));
        assert!(is_address("bücher.de/a?b", "https://xn--bcher-kva.de/a?b"));
        assert!(!is_address("Bücher und mehr", "https://xn--bcher-kva.de/"));
        assert!(!is_address("a", "about:blank"));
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
