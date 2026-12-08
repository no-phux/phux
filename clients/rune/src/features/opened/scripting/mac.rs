//! The sdef's commands: an `NSScriptCommand` subclass for each, made at
//! launch, which reads its arguments and hands the window a [`Request`].

#![allow(unsafe_code)]

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::CStr;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
use objc2::{Message as _, class, msg_send, sel};
use objc2_foundation::NSString;
use rune::AppHandle;

use super::queue::Reply;
use super::{Request, Session, action_named, folder, objects, words};
use crate::desk::Desk;

thread_local! {
    /// The window scripts act on; set once, on the main thread.
    static WINDOW: OnceCell<AppHandle<Desk>> = const { OnceCell::new() };
    /// Suspended commands, by the number their reply carries.
    static SUSPENDED: RefCell<HashMap<u64, Retained<AnyObject>>> =
        RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// How a command's arguments become a request, or the script's error.
type Read = fn(&AnyObject) -> Result<Request, String>;

/// The sdef's `<cocoa class>` names, and how each reads its command.
pub(super) const COMMANDS: [(&CStr, Read); 4] = [
    (c"PhuxRuneRunCommand", run),
    (c"PhuxRuneNewSessionCommand", new_session),
    (c"PhuxRuneShowCommand", show),
    (c"PhuxRunePerformCommand", perform_action),
];

/// `errOSAGeneralError`: what a script sees, with the message.
const SCRIPT_ERROR: isize = -2700;

fn run(command: &AnyObject) -> Result<Request, String> {
    let line = words(direct_text(command))
        .ok_or_else(|| "Give run command a command line to run.".to_owned())?;
    let folder = folder(argument_path(command, "folder"))?;
    Ok(Request::Run { line, folder })
}

fn new_session(command: &AnyObject) -> Result<Request, String> {
    let name = words(argument_text(command, "name"));
    let folder = folder(argument_path(command, "folder"))?;
    Ok(Request::NewSession { name, folder })
}

/// `show`, with a session's name or a session (`show current session`).
#[expect(
    clippy::unnecessary_wraps,
    reason = "every command reads through the same `Read`"
)]
fn show(command: &AnyObject) -> Result<Request, String> {
    let session = direct_object(command).and_then(|object| objects::session_name(&object));
    Ok(Request::Show {
        session: words(session.or_else(|| direct_text(command))),
    })
}

/// `perform`, with an action or its name or title.
fn perform_action(command: &AnyObject) -> Result<Request, String> {
    let named = direct_object(command).and_then(|object| objects::action_id(&object));
    let Some(name) = words(named.or_else(|| direct_text(command))) else {
        return Err("Give perform an action, such as \"Split Right\".".to_owned());
    };
    action_named(&name).map(Request::Perform)
}

/// `performDefaultImplementation`: read the command, then hand it to the
/// window, suspended until the window answers. Returns nothing; a bad
/// argument, or one the window couldn't do, is the script's error.
extern "C" fn perform(this: &AnyObject, _: Sel) -> *mut AnyObject {
    handle(this, || {
        let name = this.class().name();
        let (_, read) = COMMANDS
            .iter()
            .find(|(class, _)| *class == name)
            .ok_or_else(|| "phux couldn't run that command.".to_owned())?;
        read(this)
    })
}

/// Run `command` as `request` says, or answer the script with why not;
/// for the commands' own classes and for the objects a command is sent to
/// (`show current session`, `perform action "split-right"`).
pub(super) fn handle(
    command: &AnyObject,
    request: impl FnOnce() -> Result<Request, String>,
) -> *mut AnyObject {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Err(why) = request().and_then(|request| act(command, request)) {
            fail(command, &why);
        }
    }));
    if caught.is_err() {
        fail(command, "phux couldn't run that command.");
    }
    std::ptr::null_mut()
}

/// Queue `request` in the window, which brings itself forward and answers
/// `reply` once it ran: `AppleScript` and the App Intents (`intents`)
/// alike. Main thread.
pub(super) fn queue(request: Request, reply: Reply) -> Result<(), (String, Reply)> {
    WINDOW.with(|window| {
        let Some(app) = window.get() else {
            return Err(("phux has no window to do that in.".to_owned(), reply));
        };
        app.open();
        app.update(move |desk, _| desk.queue_script(request, reply));
        Ok(())
    })
}

/// Suspend `command` and queue `request` in the window, which resumes it
/// once it ran.
fn act(command: &AnyObject, request: Request) -> Result<(), String> {
    if WINDOW.with(|window| window.get().is_none()) {
        return Err("phux has no window to do that in.".to_owned());
    }
    let id = NEXT.with(|next| {
        next.set(next.get() + 1);
        next.get()
    });
    // Safety: `NSScriptCommand`'s own suspension, on the main thread,
    // inside its `performDefaultImplementation`.
    unsafe {
        let _: () = msg_send![command, suspendExecution];
    }
    SUSPENDED.with(|suspended| suspended.borrow_mut().insert(id, command.retain()));
    let reply: Reply = Box::new(move |result| resume(id, result));
    // The window exists, so this queues; the reply resumes the command.
    if let Err((why, reply)) = queue(request, reply) {
        reply(Err(why));
    }
    Ok(())
}

/// Answer suspended command `id`: its error, if any, then resume it with
/// its result. The window answers on the main thread, where it was
/// suspended.
fn resume(id: u64, result: Result<Option<Session>, String>) {
    let Some(command) = SUSPENDED.with(|suspended| suspended.borrow_mut().remove(&id)) else {
        return;
    };
    let session = match result {
        Ok(session) => session.map(|session| objects::session(&session)),
        Err(why) => {
            fail(&command, &why);
            None
        }
    };
    let result: Option<&AnyObject> = session.as_deref();
    // Safety: resumes the command suspended in `act`, on the main thread;
    // the result is a scripting object the sdef declares, or nil.
    unsafe {
        let _: () = msg_send![&*command, resumeExecutionWithResult: result];
    }
}

fn fail(command: &AnyObject, why: &str) {
    let text = NSString::from_str(why);
    // Safety: documented `NSScriptCommand` setters, on the main thread.
    unsafe {
        let _: () = msg_send![command, setScriptErrorNumber: SCRIPT_ERROR];
        let _: () = msg_send![command, setScriptErrorString: &*text];
    }
}

/// The command's direct parameter, unevaluated: text, or a specifier.
fn direct(command: &AnyObject) -> Option<Retained<AnyObject>> {
    // Safety: `directParameter` is an `NSScriptCommand` getter.
    unsafe { msg_send![command, directParameter] }
}

/// The command's direct parameter as text, if it is text.
fn direct_text(command: &AnyObject) -> Option<String> {
    text(&*direct(command)?)
}

/// The object the direct parameter names, when it is a reference such as
/// `current session` or `action "split-right"`; the first, for several.
fn direct_object(command: &AnyObject) -> Option<Retained<AnyObject>> {
    let value = direct(command)?;
    // Safety: class checks before `NSScriptObjectSpecifier`'s and
    // `NSArray`'s own getters, on the main thread scripting runs on.
    unsafe {
        let specifier: bool = msg_send![&*value, isKindOfClass: class!(NSScriptObjectSpecifier)];
        if !specifier {
            return None;
        }
        let found: Option<Retained<AnyObject>> = msg_send![&*value, objectsByEvaluatingSpecifier];
        let found = found?;
        let list: bool = msg_send![&*found, isKindOfClass: class!(NSArray)];
        if list {
            return msg_send![&*found, firstObject];
        }
        Some(found)
    }
}

/// A named argument (`<cocoa key>`), evaluated.
fn argument(command: &AnyObject, key: &str) -> Option<Retained<AnyObject>> {
    let key = NSString::from_str(key);
    // Safety: `evaluatedArguments` is an `NSDictionary` of the command's
    // arguments by their cocoa keys.
    unsafe {
        let arguments: Option<Retained<AnyObject>> = msg_send![command, evaluatedArguments];
        msg_send![&*arguments?, objectForKey: &*key]
    }
}

fn argument_text(command: &AnyObject, key: &str) -> Option<String> {
    text(&*argument(command, key)?)
}

/// A `file` argument (an `NSURL`) or a POSIX path given as text.
fn argument_path(command: &AnyObject, key: &str) -> Option<String> {
    let value = argument(command, key)?;
    // Safety: class checks before each class's own getter.
    unsafe {
        let url: bool = msg_send![&*value, isKindOfClass: class!(NSURL)];
        if url {
            let path: Option<Retained<NSString>> = msg_send![&*value, path];
            return path.map(|p| p.to_string());
        }
    }
    text(&value)
}

fn text(value: &AnyObject) -> Option<String> {
    value.downcast_ref::<NSString>().map(NSString::to_string)
}

/// Make the sdef's classes, so Cocoa scripting finds them by name, and
/// remember the window they act on. Main thread, once the app runs;
/// headless runs have no scripting.
pub(crate) fn register(app: AppHandle<Desk>) {
    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    make_classes();
    objects::install();
    WINDOW.with(|cell| {
        let _ = cell.set(app);
    });
}

/// The sdef's command classes, made once.
pub(super) fn make_classes() {
    for (name, _) in COMMANDS {
        if AnyClass::get(name).is_some() {
            continue;
        }
        let Some(mut builder) = ClassBuilder::new(name, class!(NSScriptCommand)) else {
            continue;
        };
        // Safety: the function matches `performDefaultImplementation` (no
        // arguments, returns an object), as `NSScriptCommand` declares it.
        unsafe {
            builder.add_method(
                sel!(performDefaultImplementation),
                perform as extern "C" fn(_, _) -> _,
            );
        }
        builder.register();
    }
}
