//! Finder's "New phux Tab at Folder" and "New phux Session at Folder":
//! the `NSServices` entries in the bundle's Info.plist name
//! `newTerminalAtFolder:userData:error:` and
//! `newSessionAtFolder:userData:error:`, and the provider here answers them
//! with a new tab in that folder, in the front window's session, or a new
//! session there.

use std::path::PathBuf;

/// The folders among the `file://` URLs a service was handed; a file stands
/// for the folder it is in.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn folders(urls: impl IntoIterator<Item = String>) -> Vec<PathBuf> {
    urls.into_iter()
        .filter_map(|url| path_from_url(&url))
        .filter_map(|path| super::folder_of(&path))
        .collect()
}

/// Resolve one file URL to a local path. Finder hands services file
/// reference URLs (`file:///.file/id=...`) that only Foundation resolves to
/// the real file; a hosted or non-file URL is refused.
#[cfg(target_os = "macos")]
fn path_from_url(url: &str) -> Option<PathBuf> {
    use objc2_foundation::{NSString, NSURL};

    let parsed = NSURL::URLWithString(&NSString::from_str(url))?;
    let host = parsed.host().map(|host| host.to_string());
    if !parsed.isFileURL() || !local_file_host(host.as_deref()) {
        return None;
    }
    let resolved = parsed.filePathURL()?;
    let path = resolved.path()?;
    let path = PathBuf::from(path.to_string());
    path.is_absolute().then_some(path)
}

#[cfg(not(target_os = "macos"))]
fn path_from_url(url: &str) -> Option<PathBuf> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "file" {
        return None;
    }
    if !local_file_host(parsed.host_str()) {
        return None;
    }
    parsed.to_file_path().ok()
}

/// `file:` URLs with no authority, or `localhost`, name this machine; a
/// hosted authority names another one and is refused.
fn local_file_host(host: Option<&str>) -> bool {
    host.is_none_or(|host| host.is_empty() || host.eq_ignore_ascii_case("localhost"))
}

#[cfg(target_os = "macos")]
pub(crate) use mac::register;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::cell::OnceCell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
    use objc2_foundation::NSString;

    use super::super::At;

    thread_local! {
        /// The provider, which AppKit holds weakly; set once, on the main
        /// thread.
        static PROVIDER: OnceCell<Retained<Provider>> = const { OnceCell::new() };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PhuxRuneServices"]
        struct Provider;

        impl Provider {
            #[unsafe(method(newTerminalAtFolder:userData:error:))]
            fn new_terminal_at_folder(
                &self,
                pasteboard: &AnyObject,
                _data: Option<&AnyObject>,
                _error: *mut *mut AnyObject,
            ) {
                open(pasteboard, At::Tab);
            }

            #[unsafe(method(newSessionAtFolder:userData:error:))]
            fn new_session_at_folder(
                &self,
                pasteboard: &AnyObject,
                _data: Option<&AnyObject>,
                _error: *mut *mut AnyObject,
            ) {
                open(pasteboard, At::Session);
            }
        }
    );

    /// Each folder on the service's pasteboard, opened as `at` in the
    /// window in front.
    fn open(pasteboard: &AnyObject, at: At) {
        let folders = super::folders(file_urls(pasteboard));
        let Some(app) = crate::desk::windows::front() else {
            return;
        };
        app.update(move |desk, _| {
            for folder in folders {
                desk.open_at_folder(at, folder);
            }
        });
    }

    /// The `public.file-url` strings on the service's pasteboard.
    fn file_urls(pasteboard: &AnyObject) -> Vec<String> {
        let kind = NSString::from_str("public.file-url");
        // Safety: AppKit hands the service an `NSPasteboard`, on the main
        // thread; these are its documented getters.
        unsafe {
            let items: Option<Retained<AnyObject>> = msg_send![pasteboard, pasteboardItems];
            let Some(items) = items else {
                return Vec::new();
            };
            let count: usize = msg_send![&items, count];
            (0..count)
                .filter_map(|index| {
                    let item: Retained<AnyObject> = msg_send![&items, objectAtIndex: index];
                    let url: Option<Retained<NSString>> = msg_send![&item, stringForType: &*kind];
                    url.map(|url| url.to_string())
                })
                .collect()
        }
    }

    /// Make this process the bundle's service provider. Call on the main
    /// thread once the app runs; headless runs have no services.
    pub(crate) fn register() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // Safety: `Provider` declares no ivars, so `NSObject`'s `init` is its
        // initializer; `alloc` on the main thread is checked by `mtm`.
        let provider: Retained<Provider> = unsafe { msg_send![Provider::alloc(mtm), init] };
        // Safety: `NSApp` lives for the process; main thread, checked above.
        unsafe {
            let ns_app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![&ns_app, setServicesProvider: &*provider];
        }
        PROVIDER.with(|cell| {
            let _ = cell.set(provider);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_url_is_that_folder_and_a_file_url_its_folder() {
        let dir = std::env::temp_dir().join(format!("phux-services-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        let url = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
        let got = folders([url(&dir), url(&dir.join("a.txt")), "nonsense".to_owned()]);
        assert_eq!(got, [dir.clone(), dir.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_reference_url_from_a_named_pasteboard_opens_its_folder() {
        let dir = std::env::temp_dir().join(format!("phux-services-ref-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "").unwrap();
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{NSString, NSURL};
            let url = NSURL::fileURLWithPath(&NSString::from_str(file.to_str().unwrap()));
            let reference = url
                .fileReferenceURL()
                .expect("an existing file has a file reference URL");
            assert!(reference.isFileReferenceURL());
            let text = reference.absoluteString().unwrap().to_string();
            assert!(text.starts_with("file:///.file/id="), "{text}");
            let got = folders([
                text,
                "file://remote-host/tmp/a.txt".to_owned(),
                "https://example.com/a.txt".to_owned(),
            ]);
            assert_eq!(got, [dir.canonicalize().unwrap()]);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let url = url::Url::from_file_path(&file).unwrap().to_string();
            let got = folders([
                url,
                "file://remote-host/tmp/a.txt".to_owned(),
                "https://example.com/a.txt".to_owned(),
            ]);
            assert_eq!(got, [dir.canonicalize().unwrap()]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const PLIST: &str = include_str!("../../../packaging/Info.plist");

    /// The `<string>` after each `<key>` ending in `suffix`.
    fn values(suffix: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        PLIST.split("<key>").skip(1).filter_map(move |entry| {
            let (key, rest) = entry.split_once("</key>")?;
            let value = rest
                .trim()
                .strip_prefix("<string>")?
                .split_once("</string>")?
                .0;
            key.ends_with(suffix).then_some((key, value))
        })
    }

    #[test]
    fn the_bundle_names_both_services_this_provider_answers() {
        let messages: Vec<&str> = values("NSMessage").map(|(_, v)| v).collect();
        assert_eq!(messages, ["newTerminalAtFolder", "newSessionAtFolder"]);
        for item in ["New phux Tab at Folder", "New phux Session at Folder"] {
            assert!(
                PLIST.contains(&format!("<string>{item}</string>")),
                "{item}"
            );
        }
        assert!(PLIST.contains("<string>public.folder</string>"));
    }

    #[test]
    fn every_usage_string_says_whose_request_it_is() {
        let usages: Vec<_> = values("UsageDescription").collect();
        assert!(usages.len() >= 20, "{usages:?}");
        for (key, words) in usages {
            assert!(
                words.starts_with("A program running in a phux terminal wants to")
                    || key == "NSLocalNetworkUsageDescription",
                "{key}: {words}"
            );
            assert!(
                words.ends_with('.') && !words.contains("Phux"),
                "{key}: {words}"
            );
        }
    }
}
