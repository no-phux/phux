//! The standalone page's pure decisions: what to connect to and how big.

/// The server URL and bearer the page was opened with: `?ws=` or a
/// `phux pair` link's `?url=`, and `?token=` or the link's `#token=`.
#[must_use]
pub fn connect_params(search: &str, hash: &str) -> (Option<String>, Option<String>) {
    let url = param(search, "ws").or_else(|| param(search, "url"));
    let token = param(search, "token").or_else(|| param(hash, "token"));
    (url, token)
}

/// The session the page was opened on: `?session=NAME` (or a session key).
#[must_use]
pub fn session_param(search: &str) -> Option<String> {
    param(search, "session").filter(|session| !session.is_empty())
}

/// `search` with its `session=` replaced by `session`, for the address bar
/// after a switch: a reload or a copied URL opens the same session.
#[must_use]
pub fn with_session(search: &str, session: &str) -> String {
    let encoded = String::from(js_sys::encode_uri_component(session));
    let pairs: Vec<&str> = search
        .trim_start_matches('?')
        .split('&')
        .filter(|kv| !kv.is_empty() && *kv != "session" && !kv.starts_with("session="))
        .collect();
    let session = format!("session={encoded}");
    format!(
        "?{}",
        [pairs.as_slice(), &[session.as_str()]].concat().join("&")
    )
}

fn param(pairs: &str, key: &str) -> Option<String> {
    pairs
        .trim_start_matches(['?', '#'])
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .map(|value| {
            // `+` is a space in a query, as `URLSearchParams` reads it.
            let value = value.replace('+', " ");
            js_sys::decode_uri_component(&value)
                .ok()
                .and_then(|decoded| decoded.as_string())
                .unwrap_or(value)
        })
}

/// The grid that fits `width`x`height` CSS pixels of `cell_w`x`cell_h`
/// cells, at least one cell each way; `None` until the cells are measured.
#[must_use]
pub fn fit_grid(width: f64, height: f64, cell_w: f64, cell_h: f64) -> Option<(u16, u16)> {
    let cells =
        |space: f64, cell: f64| (space / cell).floor().clamp(1.0, f64::from(u16::MAX)) as u16;
    (cell_w > 0.0 && cell_h > 0.0).then(|| (cells(width, cell_w), cells(height, cell_h)))
}
