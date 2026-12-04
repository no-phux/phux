//! Finder's "New phux Terminal at Folder" and "New phux Session at Folder":
//! the `NSServices` entries in the bundle's Info.plist name
//! `newTerminalAtFolder:userData:error:` and
//! `newSessionAtFolder:userData:error:`, and the provider here answers them
//! with a new tab in that folder, in this window's session, or a new
//! session there.

use std::path::PathBuf;

/// The folders among the `file://` URLs a service was handed; a file stands
/// for the folder it is in.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn folders(urls: impl IntoIterator<Item = String>) -> Vec<PathBuf> {
    urls.into_iter()
        .filter_map(|url| url::Url::parse(&url).ok()?.to_file_path().ok())
        .filter_map(|path| super::folder_of(&path))
        .collect()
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
    use rune::AppHandle;

    use super::super::At;
    use crate::desk::Desk;

    thread_local! {
        /// The window the service opens in, and the provider AppKit holds
        /// weakly; set once, on the main thread.
        static PROVIDER: OnceCell<(AppHandle<Desk>, Retained<Provider>)> = const { OnceCell::new() };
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

    /// Each folder on the service's pasteboard, opened as `at`.
    fn open(pasteboard: &AnyObject, at: At) {
        let folders = super::folders(file_urls(pasteboard));
        PROVIDER.with(|provider| {
            let Some((app, _)) = provider.get() else {
                return;
            };
            app.update(move |desk, _| {
                for folder in folders {
                    desk.open_at_folder(at, folder);
                }
            });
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
    pub(crate) fn register(app: AppHandle<Desk>) {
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
            let _ = cell.set((app, provider));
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
        for item in ["New phux Terminal at Folder", "New phux Session at Folder"] {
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
