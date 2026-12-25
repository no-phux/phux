//! The standalone page's decisions (`phux_web::page`) and the redial
//! schedule, under node.

use phux_web::client::backoff_ms;
use phux_web::page::{connect_params, fit_grid, session_param, with_session};
use wasm_bindgen_test::wasm_bindgen_test;

fn some(url: &str, token: &str) -> (Option<String>, Option<String>) {
    (Some(url.to_owned()), Some(token.to_owned()))
}

#[wasm_bindgen_test]
fn a_pair_link_and_the_old_parameters_both_connect() {
    // `phux pair`'s link: url in the query, token in the fragment.
    assert_eq!(
        connect_params(
            "?url=wss://10.0.0.2:8787&quic=quic://10.0.0.2:8788&name=studio%20mini&fp=AB:CD",
            "#token=c0ffee"
        ),
        some("wss://10.0.0.2:8787", "c0ffee")
    );
    // The page's own parameters, escaped by a browser, still work.
    assert_eq!(
        connect_params("?ws=wss%3A%2F%2Fh%3A1%2Fsession&token=c0ffee", ""),
        some("wss://h:1/session", "c0ffee")
    );
    // `ws=` wins over `url=`; a key is matched whole, not as a prefix.
    assert_eq!(
        connect_params("?wsx=a&url=wss://b&ws=wss://c", "#tokens=1&token=ab"),
        some("wss://c", "ab")
    );
    assert_eq!(connect_params("", ""), (None, None));
}

#[wasm_bindgen_test]
fn the_session_rides_the_query_and_a_switch_rewrites_only_it() {
    assert_eq!(
        session_param("?url=wss://h:1&session=api%20v2").as_deref(),
        Some("api v2")
    );
    // `+` is a space, as `URLSearchParams` reads a query; `%2B` is a plus.
    assert_eq!(
        session_param("?session=api+v2%2B").as_deref(),
        Some("api v2+")
    );
    assert_eq!(session_param("?session=&ws=wss://h"), None);
    assert_eq!(session_param("?sessions=api"), None);
    assert_eq!(
        with_session("?url=wss://h:1&session=old&name=mini", "api v2"),
        "?url=wss://h:1&name=mini&session=api%20v2"
    );
    assert_eq!(with_session("", "work"), "?session=work");
}

#[wasm_bindgen_test]
fn the_grid_fills_the_space_in_whole_cells() {
    assert_eq!(fit_grid(805.0, 410.0, 8.0, 17.0), Some((100, 24)));
    // Never below one cell, even with no room.
    assert_eq!(fit_grid(3.0, -20.0, 8.0, 17.0), Some((1, 1)));
    // Unmeasured cells: wait rather than guess.
    assert_eq!(fit_grid(800.0, 400.0, 0.0, 17.0), None);
}

#[wasm_bindgen_test]
fn redials_back_off_from_half_a_second_to_fifteen() {
    let schedule: Vec<u32> = (0..8).map(|n| backoff_ms(n, 0.0)).collect();
    assert_eq!(
        schedule,
        [500, 1_000, 2_000, 4_000, 8_000, 15_000, 15_000, 15_000]
    );
    // Jitter only ever redials early, by at most a quarter.
    assert_eq!(backoff_ms(0, 1.0), 375);
    assert_eq!(backoff_ms(40, 0.5), 13_125);
}
