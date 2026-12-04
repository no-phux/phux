//! `AppleScript`: the commands `packaging/phux.sdef` declares (`run command`,
//! `new session`, `show`), each an `NSScriptCommand` subclass named in the
//! sdef's `<cocoa class>`. Cocoa scripting makes one per Apple event and
//! calls `performDefaultImplementation`, on the main thread; each hands the
//! window the same call its palette command or Finder service makes.
//!
//! Folders and session names come from another process, so a folder must be
//! a directory here, and a command line only ever runs as typed into a new
//! tab's shell. macOS asks the person before another app may send these.
//!
//! A script that launched the app arrives before the server's sessions are
//! known, so each command waits for them as an opened folder does: Cocoa
//! scripting suspends it, and it resumes once it ran, or with the script's
//! error when it couldn't.

use std::path::PathBuf;

mod queue;

pub(crate) use queue::Script;

/// What a script asked for, once its arguments were read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) enum Request {
    Run {
        line: String,
        folder: Option<PathBuf>,
    },
    NewSession {
        name: Option<String>,
        folder: Option<PathBuf>,
    },
    Show {
        session: Option<String>,
    },
}

/// A folder argument: an existing directory, as a `file` or a POSIX path.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn folder(path: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(path) = path else { return Ok(None) };
    let path = PathBuf::from(path);
    if path.is_absolute() && path.is_dir() {
        Ok(Some(path))
    } else {
        Err(format!("{} isn't a folder on this Mac.", path.display()))
    }
}

/// A command line or session name: not blank, no NUL.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn words(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty() && !t.contains('\0'))
}

#[cfg(target_os = "macos")]
pub(crate) use mac::register;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::collections::HashMap;
    use std::ffi::CStr;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{Message as _, class, msg_send, sel};
    use objc2_foundation::NSString;
    use rune::AppHandle;

    use super::{Request, folder, words};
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
    const COMMANDS: [(&CStr, Read); 3] = [
        (c"PhuxRuneRunCommand", run),
        (c"PhuxRuneNewSessionCommand", new_session),
        (c"PhuxRuneShowCommand", show),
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

    #[expect(
        clippy::unnecessary_wraps,
        reason = "every command reads through the same `Read`"
    )]
    fn show(command: &AnyObject) -> Result<Request, String> {
        Ok(Request::Show {
            session: words(direct_text(command)),
        })
    }

    /// `performDefaultImplementation`: read the command, then hand it to
    /// the window, suspended until the window answers. Returns nothing; a
    /// bad argument, or one the window couldn't do, is the script's error.
    extern "C" fn perform(this: &AnyObject, _: Sel) -> *mut AnyObject {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let name = this.class().name();
            let Some((_, read)) = COMMANDS.iter().find(|(class, _)| *class == name) else {
                return;
            };
            if let Err(why) = read(this).and_then(|request| act(this, request)) {
                fail(this, &why);
            }
        }));
        if caught.is_err() {
            fail(this, "phux couldn't run that command.");
        }
        std::ptr::null_mut()
    }

    /// Suspend `command` and queue `request` in the window, which resumes
    /// it once it ran.
    fn act(command: &AnyObject, request: Request) -> Result<(), String> {
        WINDOW.with(|window| {
            let app = window
                .get()
                .ok_or_else(|| "phux has no window to do that in.".to_owned())?;
            let id = NEXT.with(|next| {
                next.set(next.get() + 1);
                next.get()
            });
            // Safety: `NSScriptCommand`'s own suspension, on the main
            // thread, inside its `performDefaultImplementation`.
            unsafe {
                let _: () = msg_send![command, suspendExecution];
            }
            SUSPENDED.with(|suspended| suspended.borrow_mut().insert(id, command.retain()));
            app.open();
            app.update(move |desk, _| {
                desk.queue_script(request, Box::new(move |result| resume(id, result)));
            });
            Ok(())
        })
    }

    /// Answer suspended command `id`: its error, if any, then resume it.
    /// The window answers on the main thread, where it was suspended.
    fn resume(id: u64, result: Result<(), String>) {
        let Some(command) = SUSPENDED.with(|suspended| suspended.borrow_mut().remove(&id)) else {
            return;
        };
        if let Err(why) = result {
            fail(&command, &why);
        }
        // Safety: resumes the command suspended in `act`, on the main thread.
        unsafe {
            let _: () = msg_send![&*command, resumeExecutionWithResult: Option::<&AnyObject>::None];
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

    /// The command's direct parameter as text, if it is text.
    fn direct_text(command: &AnyObject) -> Option<String> {
        // Safety: `directParameter` is an `NSScriptCommand` getter.
        let value: Option<Retained<AnyObject>> = unsafe { msg_send![command, directParameter] };
        text(value.as_deref()?)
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

    /// Make the sdef's command classes, so Cocoa scripting finds them by
    /// name, and remember the window they act on. Main thread, once the
    /// app runs; headless runs have no scripting.
    pub(crate) fn register(app: AppHandle<Desk>) {
        if objc2::MainThreadMarker::new().is_none() {
            return;
        }
        make_classes();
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
            // Safety: the function matches `performDefaultImplementation`
            // (no arguments, returns an object), as `NSScriptCommand`
            // declares it.
            unsafe {
                builder.add_method(
                    sel!(performDefaultImplementation),
                    perform as extern "C" fn(_, _) -> _,
                );
            }
            builder.register();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_argument_must_be_a_folder_here() {
        let here = std::env::temp_dir();
        assert_eq!(folder(None), Ok(None));
        assert_eq!(
            folder(Some(here.display().to_string())),
            Ok(Some(here.clone()))
        );
        assert!(folder(Some("relative".to_owned())).is_err());
        assert!(folder(Some("/no/such/folder/here".to_owned())).is_err());
    }

    /// Cocoa scripting's side, in process: each class exists under its sdef
    /// name as an `NSScriptCommand`, and a command missing its argument
    /// answers the script with an error rather than doing anything.
    #[cfg(target_os = "macos")]
    #[test]
    #[allow(unsafe_code)]
    fn each_command_class_answers_through_cocoa_scripting() {
        use objc2::rc::Retained;
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        mac::make_classes();
        let make = |name: &std::ffi::CStr| -> Retained<AnyObject> {
            let class = AnyClass::get(name).expect("made");
            assert_eq!(class.superclass(), Some(class!(NSScriptCommand)));
            // Safety: an `NSScriptCommand` subclass with no ivars of its own.
            unsafe { msg_send![class, new] }
        };
        let error = |command: &AnyObject| -> (isize, Option<String>) {
            // Safety: `NSScriptCommand`'s error getters.
            unsafe {
                let number: isize = msg_send![command, scriptErrorNumber];
                let text: Option<Retained<NSString>> = msg_send![command, scriptErrorString];
                (number, text.map(|t| t.to_string()))
            }
        };
        let run = make(c"PhuxRuneRunCommand");
        // Safety: the method the class added.
        let _: *mut AnyObject = unsafe { msg_send![&*run, performDefaultImplementation] };
        assert_eq!(
            error(&run),
            (
                -2700,
                Some("Give run command a command line to run.".to_owned())
            )
        );
        let show = make(c"PhuxRuneShowCommand");
        // Safety: as above; with no window registered it can't be done,
        // and says so rather than reporting success.
        let _: *mut AnyObject = unsafe { msg_send![&*show, performDefaultImplementation] };
        assert_eq!(
            error(&show),
            (-2700, Some("phux has no window to do that in.".to_owned()))
        );
    }

    #[test]
    fn blank_words_are_none() {
        assert_eq!(
            words(Some("make test".to_owned())).as_deref(),
            Some("make test")
        );
        assert_eq!(words(Some("  ".to_owned())), None);
        assert_eq!(words(Some("a\0b".to_owned())), None);
        assert_eq!(words(None), None);
    }

    /// The classes and keys the sdef names are the ones read here.
    #[test]
    fn the_sdef_names_these_commands() {
        let sdef = include_str!("../../../packaging/phux.sdef");
        for class in [
            "PhuxRuneRunCommand",
            "PhuxRuneNewSessionCommand",
            "PhuxRuneShowCommand",
        ] {
            assert!(
                sdef.contains(&format!("<cocoa class=\"{class}\"/>")),
                "{class}"
            );
        }
        for key in ["folder", "name"] {
            assert!(sdef.contains(&format!("<cocoa key=\"{key}\"/>")), "{key}");
        }
        let plist = include_str!("../../../packaging/Info.plist");
        assert!(plist.contains("<key>OSAScriptingDefinition</key>\n\t<string>phux.sdef</string>"));
        assert!(plist.contains("<key>NSAppleScriptEnabled</key>\n\t<true/>"));
    }
}
