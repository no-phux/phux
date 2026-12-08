//! The App Intents' bridge: `macos/Intents/PhuxIntents.swift`, which
//! `cargo xtask package` links into the app, calls these on the main
//! thread. Each reads its C strings the way `AppleScript` reads its
//! arguments, queues the same [`Request`] in the window (`mac::queue`) and
//! calls `done` exactly once, on the main thread: with the error, or with
//! the session it ran in. A Cargo-only build links no Swift, and nothing
//! calls them.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_void};

use super::{Request, folder, mac, words};

/// Swift's continuation: `context` back, then the error or NULL, then the
/// session's name or NULL; both borrowed for the call.
pub(super) type Done = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char);

/// A C string argument: NULL is none; not UTF-8 is none too.
///
/// # Safety
/// `text` is NULL or a NUL-terminated string live for the call.
unsafe fn argument(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // Safety: the caller's contract.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str().ok().map(str::to_owned)
}

/// Text without its NULs, for C.
fn c_text(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// Answer `done` once: the error, or the session the request ran in.
fn answer(context: *mut c_void, done: Done, result: Result<Option<String>, String>) {
    let (error, session) = match result {
        Ok(session) => (None, session.map(|s| c_text(&s))),
        Err(why) => (Some(c_text(&why)), None),
    };
    let pointer = |text: &Option<CString>| text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr());
    // Safety: Swift's callback and its context, called exactly once with
    // strings that outlive the call.
    unsafe { done(context, pointer(&error), pointer(&session)) };
}

/// Queue `request`, or answer with why it can't be read or queued.
fn ask(request: Result<Request, String>, context: *mut c_void, done: Done) {
    // The context goes back to Swift on the main thread that called.
    let context = context as usize;
    let reply = move |result: Result<Option<String>, String>| {
        answer(context as *mut c_void, done, result);
    };
    let request = match request {
        Ok(request) => request,
        Err(why) => return reply(Err(why)),
    };
    let queued = mac::queue(
        request,
        Box::new(move |result| reply(result.map(|s| s.map(|s| s.name)))),
    );
    if let Err((why, reply)) = queued {
        reply(Err(why));
    }
}

/// Run Command: `command` in a new tab, in `folder` when given.
///
/// # Safety
/// `command` and `folder` are NULL or NUL-terminated strings live for the
/// call; `done` and `context` are Swift's, called once.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn phux_intent_run(
    command: *const c_char,
    folder_path: *const c_char,
    context: *mut c_void,
    done: Done,
) {
    // Safety: the caller's contract.
    let (line, at) = unsafe { (argument(command), argument(folder_path)) };
    let request = words(line)
        .ok_or_else(|| "Give Run Command a command line to run.".to_owned())
        .and_then(|line| {
            Ok(Request::Run {
                line,
                folder: folder(at)?,
            })
        });
    ask(request, context, done);
}

/// New Session: named `name` when given, starting in `folder` when given.
///
/// # Safety
/// As [`phux_intent_run`].
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn phux_intent_new_session(
    name: *const c_char,
    folder_path: *const c_char,
    context: *mut c_void,
    done: Done,
) {
    // Safety: the caller's contract.
    let (name, at) = unsafe { (argument(name), argument(folder_path)) };
    let request = folder(at).map(|folder| Request::NewSession {
        name: words(name),
        folder,
    });
    ask(request, context, done);
}

/// Show Session: the session named `session`.
///
/// # Safety
/// As [`phux_intent_run`].
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn phux_intent_show(
    session: *const c_char,
    context: *mut c_void,
    done: Done,
) {
    // Safety: the caller's contract.
    let session = unsafe { argument(session) };
    let request = words(session)
        .map(|name| Request::Show {
            session: Some(name),
        })
        .ok_or_else(|| "Give Show Session the name of a session.".to_owned());
    ask(request, context, done);
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static HEARD: std::cell::RefCell<Vec<(Option<String>, Option<String>)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn heard(_: *mut c_void, error: *const c_char, session: *const c_char) {
        // Safety: the bridge passes NULL or strings live for the call.
        let pair = unsafe { (argument(error), argument(session)) };
        HEARD.with(|heard| heard.borrow_mut().push(pair));
    }

    fn last() -> (Option<String>, Option<String>) {
        HEARD.with(|heard| heard.borrow_mut().pop().unwrap_or_default())
    }

    /// NULL or blank arguments are refused with the scripts' own words,
    /// and the answer comes at once, exactly once.
    #[test]
    fn the_entry_points_refuse_missing_and_blank_input() {
        let context = std::ptr::null_mut();
        let blank = c"  ";
        // Safety: NULL or live C strings, and a callback that only records.
        unsafe {
            phux_intent_run(std::ptr::null(), std::ptr::null(), context, heard);
            let run = Some("Give Run Command a command line to run.".to_owned());
            assert_eq!(last(), (run.clone(), None));
            phux_intent_run(blank.as_ptr(), std::ptr::null(), context, heard);
            assert_eq!(last(), (run, None));
            phux_intent_run(c"make".as_ptr(), c"relative".as_ptr(), context, heard);
            let folder = Some("relative isn't a folder on this Mac.".to_owned());
            assert_eq!(last(), (folder.clone(), None));
            phux_intent_new_session(std::ptr::null(), c"relative".as_ptr(), context, heard);
            assert_eq!(last(), (folder, None));
            phux_intent_show(blank.as_ptr(), context, heard);
            let show = Some("Give Show Session the name of a session.".to_owned());
            assert_eq!(last(), (show.clone(), None));
            phux_intent_show(std::ptr::null(), context, heard);
            assert_eq!(last(), (show, None));
            // Valid, but this test thread has no window to queue in.
            phux_intent_new_session(c"review".as_ptr(), std::ptr::null(), context, heard);
            let window = Some("phux has no window to do that in.".to_owned());
            assert_eq!(last(), (window, None));
        }
        assert!(HEARD.with(|heard| heard.borrow().is_empty()), "once each");
    }
}
