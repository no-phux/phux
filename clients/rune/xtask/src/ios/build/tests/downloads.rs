//! `ios serve-ota`: a stable private page follows complete, correctly
//! addressed phone builds; nothing outside the site is served.

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use percent_encoding::percent_decode_str;
use plist::{Dictionary, Value};
use serde_json::json;

use super::{plist_bytes, temporary};
use crate::ios::build::ota::{BUNDLE_ID, site_documents};
use crate::ios::build::serve::{self, INFO, Release, Site, download_page, recent_releases};

const BASE: &str = "https://private.example/phone/";

struct Catalog {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Catalog {
    fn new() -> Self {
        let (dir, root) = temporary();
        fs::create_dir(root.join("scheduled")).unwrap();
        Self { _dir: dir, root }
    }

    fn publish_as(
        &self,
        name: &str,
        version: &str,
        build: &str,
        bundle: &str,
        platform: &str,
    ) -> PathBuf {
        let child = self.root.join("scheduled").join(name);
        fs::create_dir(&child).unwrap();
        let (manifest, page) = site_documents(&format!("{BASE}scheduled/{name}/"), build).unwrap();
        manifest.to_file_xml(child.join("manifest.plist")).unwrap();
        fs::write(child.join("index.html"), page).unwrap();
        let info = json!({"CFBundleIdentifier": bundle, "CFBundleVersion": build,
                          "CFBundleShortVersionString": version, "CFBundleSupportedPlatforms": [platform]});
        write_ipa(&child.join("PhuxRune.ipa"), &plist_bytes(&info));
        child
    }

    fn publish(&self, name: &str, version: &str, build: &str) -> PathBuf {
        self.publish_as(name, version, build, BUNDLE_ID, "iPhoneOS")
    }

    fn latest(&self) -> Option<Release> {
        recent_releases(&self.root, BASE).into_iter().next()
    }

    fn latest_url(&self) -> String {
        self.latest().unwrap().url
    }
}

fn write_ipa(path: &Path, info: &[u8]) {
    let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
    archive
        .start_file(INFO, zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(info).unwrap();
    archive.finish().unwrap();
}

/// Change `manifest["items"][0][key]`.
fn edit_item(child: &Path, key: &str, edit: impl FnOnce(&mut Value)) {
    let path = child.join("manifest.plist");
    let mut manifest: Dictionary = plist::from_file(&path).unwrap();
    let items = manifest.get_mut("items").unwrap().as_array_mut().unwrap();
    edit(items[0].as_dictionary_mut().unwrap().get_mut(key).unwrap());
    plist::to_file_xml(&path, &manifest).unwrap();
}

#[test]
fn numeric_marketing_then_build_order_not_directory_name_or_mtime() {
    let catalog = Catalog::new();
    catalog.publish("zzz", "0.1.9", "99");
    catalog.publish("aaa", "0.1.10", "1.41.9");
    catalog.publish("bbb", "0.1.10", "1.41.10");
    let result = catalog.latest().unwrap();
    assert_eq!(
        (result.version.as_str(), result.build.as_str()),
        ("0.1.10", "1.41.10")
    );
    assert_eq!(result.url, format!("{BASE}scheduled/bbb/"));
    let query = result.install.strip_prefix("itms-services://?").unwrap();
    let decode = |text: &str| percent_decode_str(text).decode_utf8().unwrap().into_owned();
    let pairs: Vec<(String, String)> = query
        .split('&')
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap();
            (decode(key), decode(value))
        })
        .collect();
    let manifest = format!("{BASE}scheduled/bbb/manifest.plist");
    assert_eq!(
        pairs,
        [
            ("action".into(), "download-manifest".into()),
            ("url".into(), manifest)
        ]
    );
}

#[test]
fn fallback_skips_duplicate_publications_and_incomplete_builds() {
    let catalog = Catalog::new();
    catalog.publish("old", "0.1.9", "99");
    catalog.publish("previous", "0.1.10", "9");
    let broken = catalog.publish("broken", "0.1.10", "10");
    fs::remove_file(broken.join("manifest.plist")).unwrap();
    catalog.publish("copy", "0.1.10", "11.0");
    catalog.publish("latest", "0.1.10", "11");
    let releases = recent_releases(&catalog.root, BASE);
    assert_eq!(releases.len(), 2);
    assert_eq!(releases[0].url, format!("{BASE}scheduled/latest/"));
    assert_eq!(releases[1].url, format!("{BASE}scheduled/previous/"));
}

#[test]
fn partial_or_mismatched_new_builds_do_not_replace_usable_build() {
    let catalog = Catalog::new();
    catalog.publish("usable", "0.1.33", "1.41.3");
    let incomplete = catalog.publish("partial", "0.1.99", "2");
    fs::write(incomplete.join("PhuxRune.ipa"), b"incomplete ZIP copy").unwrap();
    let mismatch = catalog.publish("mismatch", "0.1.99", "3");
    edit_item(&mismatch, "metadata", |metadata| {
        metadata
            .as_dictionary_mut()
            .unwrap()
            .insert("bundle-version".into(), "4".into());
    });
    catalog.publish_as("wrong-bundle", "0.1.99", "5", "another.app", "iPhoneOS");
    catalog.publish_as("simulator", "0.1.99", "6", BUNDLE_ID, "iPhoneSimulator");
    assert_eq!(catalog.latest_url(), format!("{BASE}scheduled/usable/"));
}

#[test]
fn truncated_xml_manifest_and_embedded_info_keep_the_usable_build() {
    let catalog = Catalog::new();
    catalog.publish("usable", "0.1.33", "1.41.3");
    let truncated = b"<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>";
    for target in ["manifest", "info"] {
        let child = catalog.publish(&format!("broken-{target}"), "0.1.99", "9");
        if target == "manifest" {
            fs::write(child.join("manifest.plist"), truncated).unwrap();
        } else {
            write_ipa(&child.join("PhuxRune.ipa"), truncated);
        }
        assert_eq!(
            catalog.latest_url(),
            format!("{BASE}scheduled/usable/"),
            "{target}"
        );
        // Isolate the next parser case from this malformed candidate.
        fs::remove_file(child.join("manifest.plist")).unwrap();
    }
}

#[test]
fn external_asset_addresses_and_symlinked_files_are_not_install_candidates() {
    let catalog = Catalog::new();
    catalog.publish("usable", "0.1.33", "1.41.3");
    let external = catalog.publish("external", "0.1.99", "2");
    edit_item(&external, "assets", |assets| {
        let asset = assets.as_array_mut().unwrap()[0]
            .as_dictionary_mut()
            .unwrap();
        asset.insert(
            "url".into(),
            "https://elsewhere.example/PhuxRune.ipa".into(),
        );
    });
    let linked = catalog.publish("linked", "0.1.99", "3");
    fs::remove_file(linked.join("PhuxRune.ipa")).unwrap();
    let usable = catalog.root.join("scheduled/usable/PhuxRune.ipa");
    std::os::unix::fs::symlink(usable, linked.join("PhuxRune.ipa")).unwrap();
    std::os::unix::fs::symlink(&external, catalog.root.join("scheduled/alias")).unwrap();
    assert_eq!(catalog.latest_url(), format!("{BASE}scheduled/usable/"));
}

#[test]
fn empty_catalog_has_no_install_action() {
    assert!(Catalog::new().latest().is_none());
    let page = download_page(&[]);
    assert!(page.contains("No phone build published yet"));
    assert!(!page.contains("itms-services:"));
    assert!(!page.contains("Previous build"));
}

/// One request: status, headers and body.
fn request(port: u16, path: &str, method: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
    request_with(port, path, method, "")
}

fn request_with(
    port: u16,
    path: &str,
    method: &str,
    extra: &str,
) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(response[..split].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines.map(|line| {
        let (key, value) = line.split_once(": ").unwrap();
        (key.to_owned(), value.to_owned())
    });
    (status, headers.collect(), response[split + 4..].to_vec())
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> &'a str {
    &headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .expect(name)
        .1
}

/// A server for `root` on its own thread; it ends with the test process.
fn serving(root: &Path) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tiny_http::Server::from_listener(listener, None).unwrap();
    let site = Arc::new(Site {
        directory: root.to_path_buf(),
        base_url: BASE.into(),
    });
    std::thread::spawn(move || serve::serve_forever(&server, &site));
    port
}

#[test]
fn interrupted_ipa_download_resumes_only_for_the_matching_build() {
    let catalog = Catalog::new();
    catalog.publish("first", "1", "1");
    let port = serving(&catalog.root);
    let path = "/scheduled/first/PhuxRune.ipa";
    let (_, headers, all) = request(port, path, "GET");
    assert_eq!(header(&headers, "Accept-Ranges"), "bytes");
    let tag = header(&headers, "ETag");
    let get = |spec: &str, validator: &str| {
        request_with(
            port,
            path,
            "GET",
            &format!("Range: bytes={spec}\r\nIf-Range: {validator}\r\n"),
        )
    };
    let (status, headers, mut first) = get("0-9", tag);
    assert_eq!(status, 206);
    assert_eq!(
        header(&headers, "Content-Range"),
        format!("bytes 0-9/{}", all.len())
    );
    assert_eq!(first.len(), 10);
    first.extend(get("10-", tag).2);
    assert_eq!(first, all);
    assert_eq!(get("-10", tag).2, all[all.len() - 10..]);
    assert_eq!(get("10-", "\"old\"").2, all);
    assert_eq!(get("999999-", tag).0, 416);
}

#[test]
fn cached_page_drops_a_damaged_or_removed_ipa() {
    let catalog = Catalog::new();
    let child = catalog.publish("first", "1", "1");
    let port = serving(&catalog.root);
    let page = || String::from_utf8(request(port, "/scheduled/", "GET").2).unwrap();
    assert!(page().contains("Install on iPhone"));
    fs::write(child.join("PhuxRune.ipa"), b"broken").unwrap();
    assert!(!page().contains("itms-services:"));
    fs::remove_dir_all(child).unwrap();
    assert!(page().contains("No phone build"));
}

#[test]
fn live_page_updates_without_server_restart_and_keeps_immutable_assets() {
    let catalog = Catalog::new();
    let first = catalog.publish("first", "0.1.33", "1.41.3");
    let port = serving(&catalog.root);
    let (status, headers, body) = request(port, "/scheduled/", "GET");
    assert_eq!(
        (status, header(&headers, "Cache-Control")),
        (200, "no-store")
    );
    assert!(String::from_utf8_lossy(&body).contains("Version 0.1.33"));
    assert!(!String::from_utf8_lossy(&body).contains("Previous build"));
    catalog.publish("next", "0.1.34", "1.41.4");
    let (status, _, body) = request(port, "/scheduled/", "GET");
    let text = String::from_utf8_lossy(&body).into_owned();
    assert_eq!(status, 200);
    let (latest, previous) = text.split_once("<details>").unwrap();
    assert!(latest.contains("Version 0.1.34") && latest.contains("Build 1.41.4"));
    assert!(text.len() < 2400 && !text.contains("<script"));
    assert!(latest.contains("class=install"));
    assert!(latest.contains("scheduled%2Fnext%2Fmanifest.plist"));
    assert!(latest.contains("scheduled/next/PhuxRune.ipa"));
    assert!(previous.contains("Previous build · 1.41.3") && previous.contains("Version 0.1.33"));
    assert!(previous.contains("scheduled%2Ffirst%2Fmanifest.plist"));
    assert!(previous.contains("scheduled/first/PhuxRune.ipa"));
    assert!(previous.contains("iOS may refuse"));
    assert_eq!(text.matches("itms-services:").count(), 2);
    let (status, head_headers, head_body) = request(port, "/scheduled/index.html", "HEAD");
    assert_eq!((status, head_body.as_slice()), (200, &b""[..]));
    assert_eq!(
        header(&head_headers, "Content-Length")
            .parse::<usize>()
            .unwrap(),
        body.len()
    );
    let (status, headers, _) = request(port, "/scheduled", "GET");
    assert_eq!(
        (status, header(&headers, "Location")),
        (308, format!("{BASE}scheduled/").as_str())
    );
    let (status, headers, asset) = request(port, "/scheduled/first/PhuxRune.ipa", "GET");
    assert_eq!(
        (status, header(&headers, "Content-Type")),
        (200, "application/octet-stream")
    );
    assert_eq!(asset, fs::read(first.join("PhuxRune.ipa")).unwrap());
    let (status, headers, _) = request(port, "/scheduled/first?x=1", "GET");
    assert_eq!(
        (status, header(&headers, "Location")),
        (301, "/scheduled/first/?x=1")
    );
    assert_eq!(request(port, "/scheduled/first/", "POST").0, 501);
}

#[test]
fn nothing_outside_the_site_is_served() {
    let (_outside, secret) = temporary();
    fs::write(secret.join("secret.txt"), b"private").unwrap();
    let catalog = Catalog::new();
    fs::write(catalog.root.join("public.txt"), b"public").unwrap();
    std::os::unix::fs::symlink(secret.join("secret.txt"), catalog.root.join("linked.txt")).unwrap();
    let port = serving(&catalog.root);
    assert_eq!(request(port, "/public.txt", "GET").2, b"public");
    let escapes = [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/scheduled/%2E%2E/%2E%2E/public.txt",
        "/linked.txt",
        "/missing.txt",
    ];
    for path in escapes {
        let (status, _, body) = request(port, path, "GET");
        assert!(status == 404 || body == b"public", "{path}: {status}");
        assert_ne!(body, b"private", "{path}");
    }
    assert_eq!(request(port, "/linked.txt", "GET").0, 404);
}
