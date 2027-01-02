use super::{
    API_RELEASES, Build, Channel, Product, Version, api_asset_url, api_release_lookup, asset,
    is_newer, manifest_url, parse,
};

const STABLE: &str = include_str!("../../../../packaging/release-manifest/stable.json");
const NEXT: &str = include_str!("../../../../packaging/release-manifest/next.json");
const BLOOD: &str = include_str!("../../../../packaging/release-manifest/blood.json");
const LTS: &str = include_str!("../../../../packaging/release-manifest/lts.json");
const LINUX: &str = "x86_64-unknown-linux-gnu";

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

#[test]
fn versions_are_strict_and_ordered() {
    assert!(version("0.13.0") > version("0.12.10"));
    assert_eq!(version("10.0.1").to_string(), "10.0.1");
    for text in [
        "",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "01.2.3",
        "1.2.x",
        "1.2.3-rc.1",
        "+1.2.3",
    ] {
        assert_eq!(Version::parse(text), None, "{text:?}");
    }
}

#[test]
fn channels_and_manifest_urls() {
    assert_eq!(Channel::parse("latest"), Some(Channel::Stable));
    assert_eq!(Channel::parse("next"), Some(Channel::Next));
    assert_eq!(Channel::parse("lts"), Some(Channel::Lts));
    // Whoever chose blood has next, and a build keeps its name.
    assert_eq!(Channel::parse("blood"), Some(Channel::Next));
    assert_eq!(Channel::named("blood"), Some(Channel::Blood));
    assert_eq!(Channel::Lts.as_str(), "lts");
    assert_eq!(Channel::parse("nightly"), None);
    assert_eq!(
        manifest_url(Channel::Next),
        "https://github.com/no-phux/phux/releases/download/channels/next.json"
    );
}

/// ADR-0176 decision 1, row by row.
#[test]
fn asset_names_follow_the_one_table() {
    let sha = "a".repeat(40);
    let stable = Build::Stable(version("1.2.3"));
    let next = Build::Commit(Channel::Next, sha.clone());
    let rows = [
        (
            Product::Phux,
            &stable,
            "v1.2.3/phux-v1.2.3-x86_64-unknown-linux-gnu.tar.gz".to_owned(),
        ),
        (
            Product::Phux,
            &next,
            format!("next/phux-next.{sha}-x86_64-unknown-linux-gnu.tar.gz"),
        ),
    ];
    for (product, build, path) in rows {
        let asset = asset(product, build, LINUX);
        assert_eq!(
            asset.url,
            format!("https://github.com/no-phux/phux/releases/download/{path}")
        );
        assert!(path.ends_with(&format!("/{}", asset.name)));
        assert!(asset.name.starts_with(&asset.stem));
        assert_eq!(asset.sidecar_url(), format!("{}.sha256", asset.url));
        assert_eq!(
            asset.signature_url(),
            format!("{}.sha256.minisig", asset.url)
        );
    }
}

#[test]
fn a_release_asset_maps_to_its_api_lookup() {
    let asset = asset(
        Product::Phux,
        &Build::Commit(Channel::Next, "a".repeat(40)),
        LINUX,
    );
    let (lookup, name) = api_release_lookup(&asset.url).unwrap();
    assert_eq!(lookup, format!("{API_RELEASES}/tags/next"));
    assert_eq!(name, asset.name);
    assert_eq!(
        api_release_lookup(&manifest_url(Channel::Stable)),
        Some((
            format!("{API_RELEASES}/tags/channels"),
            "stable.json".to_owned()
        ))
    );
    for url in [
        "https://evil.example/no-phux/phux/releases/download/next/x.tar.gz",
        "https://github.com/no-phux/phux/releases/download/next",
        "https://github.com/no-phux/phux/releases/download/next/",
        "https://github.com/no-phux/phux/releases/download/../x/y",
        "https://github.com/no-phux/phux/releases/download/next/a/b",
        "https://github.com/no-phux/phux/releases/download/next/x?y=1",
    ] {
        assert_eq!(api_release_lookup(url), None, "{url}");
    }
}

#[test]
fn only_this_repositorys_numeric_asset_is_downloaded_from_the_api() {
    let api = format!("{API_RELEASES}/assets");
    let body = format!(
        r#"{{"assets":[
            {{"name":"a.json","url":"{api}/11"}},
            {{"name":"b.json","url":"https://evil.example/assets/12"}},
            {{"name":"c.json","url":"{api}/13/../14"}}
        ]}}"#
    );
    assert_eq!(api_asset_url(&body, "a.json"), Some(format!("{api}/11")));
    for name in ["b.json", "c.json", "missing.json"] {
        assert_eq!(api_asset_url(&body, name), None, "{name}");
    }
    assert_eq!(api_asset_url("not json", "a.json"), None);
}

#[test]
fn an_update_is_a_switch_a_new_commit_or_a_higher_version() {
    let (old, new) = (
        Build::Stable(version("1.2.3")),
        Build::Stable(version("1.3.0")),
    );
    let (a, b) = (
        Build::Commit(Channel::Next, "a".into()),
        Build::Commit(Channel::Next, "b".into()),
    );
    assert!(is_newer(&old, &new) && !is_newer(&new, &old) && !is_newer(&new, &new));
    assert!(is_newer(&a, &b) && !is_newer(&a, &a));
    assert!(is_newer(&a, &new) && is_newer(&new, &a));
    // The same commit on another branch's channel is still a switch.
    let blood = Build::Commit(Channel::Blood, "a".into());
    assert!(is_newer(&a, &blood) && is_newer(&blood, &a) && !is_newer(&blood, &blood));
}

#[test]
fn a_build_is_labelled_by_its_channel_and_short_commit() {
    let at = version("0.32.0");
    assert_eq!(Build::Stable(at).label(at), "0.32.0");
    for (channel, label) in [
        (Channel::Next, "0.32.0+next.0123456"),
        (Channel::Blood, "0.32.0+blood.0123456"),
    ] {
        assert_eq!(channel.build(at, "0123456789abcdef").label(at), label);
    }
}

#[test]
fn the_golden_manifests_parse() {
    for (body, channel, assets) in [
        (STABLE, Channel::Stable, Channel::Stable),
        (NEXT, Channel::Next, Channel::Next),
        (BLOOD, Channel::Blood, Channel::Blood),
        (LTS, Channel::Lts, Channel::Stable),
    ] {
        let phux = parse(body, channel, Product::Phux, LINUX).unwrap().unwrap();
        assert_eq!(
            (phux.version, phux.protocol.as_str()),
            (version("9.8.7"), "0.9")
        );
        assert_eq!(phux.sha256, "2".repeat(64));
        assert_eq!(phux.build.channel(), assets);
    }
    // An lts manifest is not a stable one, nor the reverse.
    assert!(parse(LTS, Channel::Stable, Product::Phux, LINUX).is_err());
    assert!(parse(STABLE, Channel::Lts, Product::Phux, LINUX).is_err());
    let next = parse(NEXT, Channel::Next, Product::Phux, LINUX)
        .unwrap()
        .unwrap();
    assert_eq!(next.build.tag(), format!("next.{}", "a".repeat(40)));
}

#[test]
fn every_malformed_field_is_refused() {
    let cases = [
        ("\"schema_version\": 1", "\"schema_version\": 2"),
        ("\"channel\": \"stable\"", "\"channel\": \"next\""),
        ("\"version\": \"9.8.7\"", "\"version\": \"9.8.07\""),
        ("\"protocol\": \"0.9\"", "\"protocol\": \"0.09\""),
        (&"a".repeat(40), &"A".repeat(40)),
        (&"2".repeat(64), &"2".repeat(63)),
    ];
    for (from, to) in cases {
        assert!(STABLE.contains(from), "the fixture lacks {from}");
        let tampered = STABLE.replacen(from, to, 1);
        let err = parse(&tampered, Channel::Stable, Product::Phux, LINUX).unwrap_err();
        assert!(err.to_string().contains("stable release manifest"), "{err}");
    }
    assert!(parse("not json", Channel::Stable, Product::Phux, LINUX).is_err());
    assert!(
        parse(
            STABLE,
            Channel::Stable,
            Product::Phux,
            "riscv64gc-unknown-linux-gnu"
        )
        .is_err()
    );
}

#[test]
fn an_absent_product_is_unpublished_and_extra_members_are_ignored() {
    let empty = r#"{"schema_version": 1, "channel": "next", "products": {}}"#;
    assert_eq!(parse(empty, Channel::Next, Product::Phux, LINUX), Ok(None));
    let additive = STABLE.replacen("\"protocol\"", "\"future\": \"x\",\n      \"protocol\"", 1);
    assert!(
        parse(&additive, Channel::Stable, Product::Phux, LINUX)
            .unwrap()
            .is_some()
    );
}
