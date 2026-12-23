//! `ios serve-ota`: serve only an OTA site's public files, with a live
//! scheduled-download page.
//!
//! Reuse the existing loopback listener behind private HTTPS. Published
//! build folders stay immutable; /scheduled/ selects the two newest complete
//! builds on read. This server never signs, installs, pairs, or reads
//! private delivery receipts.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};
use clap::Parser;
use percent_encoding::percent_decode_str;
use plist::Dictionary;
use serde::Deserialize;
use tiny_http::{Header, Method, Request, Response, Server};

use super::ota::{BUNDLE_ID, checked_base_url, escape, install_link, quote, strings, text};

mod ipa;

const FILES: [&str; 3] = ["index.html", "manifest.plist", "PhuxRune.ipa"];

pub(crate) const INFO: &str = "Payload/Phux Rune.app/Info.plist";
/// The most a manifest or an embedded Info.plist may weigh.
const SMALL: u64 = 65_536;

/// Serve only an OTA site's public files, with a live scheduled-download page.
#[derive(Debug, Parser)]
#[command(name = "cargo xtask ios serve-ota")]
struct Args {
    /// The public site only, never packaging output.
    #[arg(long)]
    directory: PathBuf,
    /// The existing private HTTPS URL mapped to this directory.
    #[arg(long)]
    base_url: String,
    /// The existing loopback listener port.
    #[arg(long)]
    port: u16,
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let args = Args::parse_from(std::iter::once("ios serve-ota".to_owned()).chain(args));
    let directory = args.directory.canonicalize()?;
    if !directory.is_dir() {
        bail!("directory must be the existing public OTA site");
    }
    let site = Arc::new(Site {
        directory,
        base_url: checked_base_url(&args.base_url)?,
    });
    let server = Server::http(("127.0.0.1", args.port)).map_err(|error| anyhow!(error))?;
    let port = server
        .server_addr()
        .to_ip()
        .map_or(args.port, |address| address.port());
    println!("OTA downloads listening on 127.0.0.1:{port}");
    serve_forever(&server, &site);
    Ok(0)
}

/// A complete, correctly addressed build's download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub version: String,
    pub build: String,
    pub url: String,
    pub install: String,
}

#[derive(Deserialize)]
struct Manifest {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    assets: Vec<Asset>,
    metadata: Metadata,
}

#[derive(Deserialize)]
struct Asset {
    kind: String,
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Metadata {
    bundle_identifier: String,
    bundle_version: String,
    kind: String,
}

/// A numeric bundle version, padded to three parts for ordering.
fn version_key(value: &str) -> Option<[u64; 3]> {
    let parts: Vec<&str> = value.split('.').collect();
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if parts.len() > 3 || !parts.iter().all(digits) {
        return None;
    }
    let mut key = [0; 3];
    for (slot, part) in key.iter_mut().zip(parts) {
        *slot = part.parse().ok()?;
    }
    Some(key)
}

/// The embedded Info.plist of the IPA at `path`, if it holds exactly one.
fn embedded_info(path: &Path) -> Option<Dictionary> {
    let mut archive = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let named = |name: &zip::result::ZipResult<_>| matches!(name, Ok(name) if name == INFO);
    if archive.file_names().filter(named).count() != 1 {
        return None;
    }
    let entry = archive
        .by_name(INFO)
        .ok()
        .filter(|entry| entry.size() <= SMALL)?;
    let mut data = Vec::new();
    entry.take(SMALL).read_to_end(&mut data).ok()?;
    plist::from_bytes(&data).ok()
}

type Order = ([u64; 3], [u64; 3], String);

/// One published child, if it is complete and addresses itself: an
/// incomplete copy must not replace the last usable download.
fn candidate(child: &Path, base_url: &str) -> Option<(Order, Release)> {
    let name = child.file_name()?.to_str()?;
    let files = FILES.map(|file| child.join(file));
    let plain = |path: &PathBuf| path.is_file() && !path.is_symlink();
    if !child.is_dir() || child.is_symlink() || !files.iter().all(plain) {
        return None;
    }
    let [_, manifest, ipa] = files;
    let public = format!("{base_url}scheduled/{}/", quote(name));
    if fs::metadata(&manifest).ok()?.len() > SMALL {
        return None;
    }
    let manifest: Manifest = plist::from_file(&manifest).ok()?;
    let [Item { assets, metadata }] = &manifest.items[..] else {
        return None;
    };
    let packages = assets
        .iter()
        .filter(|asset| asset.kind == "software-package");
    let packages: Vec<&str> = packages
        .map(|asset| asset.url.as_deref())
        .collect::<Option<_>>()?;
    let addressed = packages == [format!("{public}PhuxRune.ipa")];
    if metadata.bundle_identifier != BUNDLE_ID || metadata.kind != "software" || !addressed {
        return None;
    }
    let build = metadata.bundle_version.clone();
    let build_order = version_key(&build)?;
    let info = embedded_info(&ipa)?;
    let identity = [
        text(&info, "CFBundleIdentifier")?,
        text(&info, "CFBundleVersion")?,
    ];
    let device = strings(&info, "CFBundleSupportedPlatforms") == Some(vec!["iPhoneOS"]);
    if identity != [BUNDLE_ID, build.as_str()] || !device {
        return None;
    }
    let version = text(&info, "CFBundleShortVersionString")?.to_owned();
    let order = (version_key(&version)?, build_order, name.to_owned());
    let install = install_link(&format!("{public}manifest.plist"));
    Some((
        order,
        Release {
            version,
            build,
            url: public,
            install,
        },
    ))
}

/// Read complete published children of `scheduled/`, never private
/// packaging output: the newest marketing version, then build.
pub(crate) fn recent_releases(directory: &Path, base_url: &str) -> Vec<Release> {
    let scheduled = directory.join("scheduled");
    if !scheduled.is_dir() || scheduled.is_symlink() {
        return Vec::new();
    }
    let Ok(children) = fs::read_dir(&scheduled) else {
        return Vec::new();
    };
    let mut releases: Vec<_> = children
        .flatten()
        .filter_map(|child| candidate(&child.path(), base_url))
        .collect();
    releases.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    // Folder names break ties, but a second copy is never a fallback.
    releases.dedup_by_key(|((version, build, _), _)| (*version, *build));
    releases
        .into_iter()
        .take(2)
        .map(|(_, release)| release)
        .collect()
}

const STYLE: &str = "body{margin:0;min-height:100svh;background:radial-gradient(ellipse at top,#163533,transparent 70%) no-repeat #0b1014;\
color:#bac7cf;font:16px/1.5 system-ui;text-align:center}main{max-width:22rem;margin:auto;padding:12svh 6vw 2rem}\
h1{color:white;letter-spacing:-.05em;font-size:2.6rem;margin:0}b{color:#73f2bb;font:700 2rem monospace}\
a,summary{color:inherit;display:block;padding:.8rem;cursor:pointer}summary{display:list-item}\
.install{background:#73f2bb;color:#06251d;font-weight:700;text-decoration:none;border-radius:1rem;margin-top:1.5rem}\
a:active{opacity:.7}details,footer{border-top:1px solid #ffffff26;font-size:.9rem}footer{padding-top:1rem}";

pub(crate) fn download_page(releases: &[Release]) -> String {
    let links = |release: &Release, label: &str| {
        let (install, url) = (escape(&release.install), escape(&release.url));
        format!(
            "<a class=install href='{install}'>{label}</a><a href='{url}PhuxRune.ipa'>Download IPA</a>"
        )
    };
    let content = releases.first().map_or_else(
        || "<p>No phone build published yet.</p>".into(),
        |r| {
            format!(
                "Version {} · Build {}{}",
                escape(&r.version),
                escape(&r.build),
                links(r, "Install on iPhone")
            )
        },
    );
    let fallback = releases.get(1).map_or_else(String::new, |r| {
        format!("<details><summary>Previous build · {}</summary>Version {} · iOS may refuse a downgrade.{}</details>",
            escape(&r.build), escape(&r.version), links(r, "Install previous build"))
    });
    format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
<title>Install Phux</title><link rel=icon href=data:,><style>{STYLE}</style>\
<main><b aria-hidden=true>&gt;_</b><h1>Phux</h1>{content}{fallback}\
<footer>Use Safari on your paired iPhone with Tailscale on. Keep the app installed to update.</footer></main></html>"
    )
}

// Published folders are immutable. Check the small file inventory on each
// request so a replacement, removal or partial copy invalidates the page.
#[derive(PartialEq)]
struct Stamp(PathBuf, u64, std::time::SystemTime, #[cfg(unix)] u64);

fn inventory(root: &Path) -> Option<Vec<Stamp>> {
    let dir = root.join("scheduled");
    if dir.is_symlink() {
        return None;
    }
    let mut files = Vec::new();
    for child in fs::read_dir(dir).ok()? {
        let child = child.ok()?;
        if !child.file_type().ok()?.is_dir() {
            continue;
        }
        for name in FILES {
            let path = child.path().join(name);
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() {
                return None;
            }
            files.push(Stamp(
                path,
                meta.len(),
                meta.modified().ok()?,
                #[cfg(unix)]
                std::os::unix::fs::MetadataExt::ino(&meta),
            ));
        }
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Some(files)
}

#[derive(Default)]
struct Page {
    files: Option<Vec<Stamp>>,
    html: String,
}

impl Page {
    fn render(&mut self, site: &Site) -> String {
        let files = inventory(&site.directory);
        if files.is_none() || self.files != files {
            self.html = download_page(&recent_releases(&site.directory, &site.base_url));
            self.files = files;
        }
        self.html.clone()
    }
}

/// The public site a server answers for.
#[derive(Debug)]
pub(crate) struct Site {
    pub directory: PathBuf,
    pub base_url: String,
}

/// Answer requests until the listener closes, each on its own thread.
pub(crate) fn serve_forever(server: &Server, site: &Arc<Site>) {
    let page = Arc::new(Mutex::new(Page::default()));
    for request in server.incoming_requests() {
        let site = Arc::clone(site);
        let page = Arc::clone(&page);
        std::thread::spawn(move || {
            if let Err(error) = respond(request, &site, &page) {
                eprintln!("serve-ota: {error}");
            }
        });
    }
}

fn header(name: &str, value: &str) -> io::Result<Header> {
    Header::from_bytes(name, value).map_err(|()| io::Error::other("invalid header"))
}

/// What a request path names below the site root.
enum Found {
    File(PathBuf),
    /// A directory asked for without its trailing slash.
    Directory,
    Missing,
}

/// The file `path` names under `root`, as a static file server reads it:
/// `.` and `..` segments are dropped, a directory serves its index.html,
/// and nothing resolves outside the root, through links or otherwise.
fn locate(root: &Path, path: &str) -> Found {
    let decoded = percent_decode_str(path).decode_utf8_lossy();
    let mut target = root.to_path_buf();
    target.extend(
        decoded
            .split('/')
            .filter(|part| !matches!(*part, "" | "." | "..")),
    );
    if target.is_dir() && !path.ends_with('/') {
        return Found::Directory;
    } else if target.is_dir() {
        target.push("index.html");
    } else if path.ends_with('/') {
        return Found::Missing;
    }
    match (target.canonicalize(), root.canonicalize()) {
        (Ok(real), Ok(root)) if real.starts_with(&root) && real.is_file() => Found::File(real),
        _ => Found::Missing,
    }
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("html" | "htm") => "text/html",
        Some("plist") => "text/xml",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("txt") => "text/plain",
        _ => "application/octet-stream",
    }
}

fn respond(request: Request, site: &Site, cache: &Mutex<Page>) -> io::Result<()> {
    if !matches!(request.method(), Method::Get | Method::Head) {
        return request.respond(Response::empty(501));
    }
    let url = request.url().to_owned();
    let (path, query) = url
        .split_once('?')
        .map_or((url.as_str(), None), |(p, q)| (p, Some(q)));
    let path = path.split('#').next().unwrap_or_default();
    if path == "/scheduled" {
        let location = header("Location", &format!("{}scheduled/", site.base_url))?;
        return request.respond(Response::empty(308).with_header(location));
    }
    if matches!(path, "/scheduled/" | "/scheduled/index.html") {
        let page = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .render(site);
        let response = Response::from_string(page)
            .with_header(header("Content-Type", "text/html; charset=utf-8")?)
            .with_header(header("Cache-Control", "no-store")?)
            .with_header(header("X-Content-Type-Options", "nosniff")?);
        return request.respond(response);
    }
    match locate(&site.directory, path) {
        Found::File(file) if file.extension().is_some_and(|ext| ext == "ipa") => {
            ipa::send(request, File::open(file)?)
        }
        Found::File(file) => {
            let response =
                Response::from_file(File::open(&file)?).with_chunked_threshold(usize::MAX);
            request.respond(response.with_header(header("Content-Type", content_type(&file))?))
        }
        Found::Directory => {
            let query = query.map_or_default(|query| format!("?{query}"));
            let location = header("Location", &format!("{path}/{query}"))?;
            request.respond(Response::empty(301).with_header(location))
        }
        Found::Missing => request.respond(Response::empty(404)),
    }
}
