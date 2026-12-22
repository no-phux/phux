//! The sdef's objects: the application's `session` and `action` elements
//! and its `current session`, which Cocoa scripting reads through
//! key-value coding on `NSApplication` (the sdef's `<cocoa key>`s), and the
//! `PhuxRuneScriptSession` and `PhuxRuneScriptAction` classes they answer
//! with. A session is read from the [`View`] the window last published; it
//! is a reference by its id, so a script can keep it and use it again.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::CStr;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Imp, NSObject, Sel};
use objc2::{
    AllocAnyThread as _, ClassType as _, DefinedClass as _, class, define_class, msg_send,
};
use objc2_foundation::NSString;

use super::{Request, Session, View, action_named, actions, mac};

thread_local! {
    /// What the window last published; read on the main thread, where
    /// Cocoa scripting runs.
    static VIEW: RefCell<View> = RefCell::new(View::default());
}

/// The application's element keys, as the sdef names them.
const SESSIONS: &str = "phuxScriptSessions";
const ACTIONS: &str = "phuxScriptActions";

pub(super) fn publish(view: View) {
    VIEW.with(|cell| *cell.borrow_mut() = view);
}

/// A session's fields, kept by its scripting object.
#[derive(Debug)]
pub(super) struct SessionFields {
    id: String,
    name: String,
    current: bool,
}

/// An action's fields: its `[rune.keys]` name and its title.
#[derive(Debug)]
pub(super) struct ActionFields {
    id: String,
    name: String,
}

define_class!(
    // Safety: `NSObject` has no subclassing requirements, and the class
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PhuxRuneScriptSession"]
    #[ivars = SessionFields]
    pub(super) struct ScriptSession;

    impl ScriptSession {
        #[unsafe(method_id(uniqueID))]
        fn unique_id(&self) -> Retained<NSString> {
            NSString::from_str(&self.ivars().id)
        }

        #[unsafe(method_id(name))]
        fn name(&self) -> Retained<NSString> {
            NSString::from_str(&self.ivars().name)
        }

        #[unsafe(method(isCurrent))]
        fn is_current(&self) -> bool {
            self.ivars().current
        }

        #[unsafe(method_id(objectSpecifier))]
        fn object_specifier(&self) -> Option<Retained<AnyObject>> {
            specifier(SESSIONS, &self.ivars().id)
        }

        /// `show` sent to a session (the sdef's `<responds-to>`).
        #[unsafe(method(handleShowScriptCommand:))]
        fn handle_show(&self, command: &AnyObject) -> *mut AnyObject {
            let show = show(self);
            mac::handle(command, || Ok(show))
        }
    }
);

define_class!(
    // Safety: as `ScriptSession`.
    #[unsafe(super(NSObject))]
    #[name = "PhuxRuneScriptAction"]
    #[ivars = ActionFields]
    pub(super) struct ScriptAction;

    impl ScriptAction {
        #[unsafe(method_id(uniqueID))]
        fn unique_id(&self) -> Retained<NSString> {
            NSString::from_str(&self.ivars().id)
        }

        #[unsafe(method_id(name))]
        fn name(&self) -> Retained<NSString> {
            NSString::from_str(&self.ivars().name)
        }

        #[unsafe(method_id(objectSpecifier))]
        fn object_specifier(&self) -> Option<Retained<AnyObject>> {
            specifier(ACTIONS, &self.ivars().id)
        }

        /// `perform` sent to an action (the sdef's `<responds-to>`).
        #[unsafe(method(handlePerformScriptCommand:))]
        fn handle_perform(&self, command: &AnyObject) -> *mut AnyObject {
            mac::handle(command, || action_named(&self.ivars().id).map(Request::Perform))
        }
    }
);

/// `session id "ID" of application`, the reference a script keeps.
fn specifier(key: &str, id: &str) -> Option<Retained<AnyObject>> {
    let (key, id) = (NSString::from_str(key), NSString::from_str(id));
    // Safety: `NSScriptClassDescription` and `NSUniqueIDSpecifier`'s
    // documented class method and initializer; the application is the
    // top-level container, whose own specifier is nil.
    unsafe {
        let description: Option<Retained<AnyObject>> = msg_send![
            class!(NSScriptClassDescription),
            classDescriptionForClass: class!(NSApplication)
        ];
        let description = description?;
        let made: Allocated<AnyObject> = msg_send![class!(NSUniqueIDSpecifier), alloc];
        msg_send![
            made,
            initWithContainerClassDescription: &*description,
            containerSpecifier: Option::<&AnyObject>::None,
            key: &*key,
            uniqueID: &*id
        ]
    }
}

/// `session`'s scripting object.
pub(super) fn session(session: &Session) -> Retained<AnyObject> {
    let current = VIEW.with(|view| view.borrow().current.as_ref() == Some(&session.name));
    let fields = SessionFields {
        id: session.id.clone(),
        name: session.name.clone(),
        current,
    };
    let this = ScriptSession::alloc().set_ivars(fields);
    // Safety: `NSObject`'s `init`, once the ivars are set.
    let made: Retained<ScriptSession> = unsafe { msg_send![super(this), init] };
    made.into()
}

fn action(command: &crate::keys::Command) -> Retained<AnyObject> {
    let fields = ActionFields {
        id: command.id(),
        name: command.title.to_owned(),
    };
    let this = ScriptAction::alloc().set_ivars(fields);
    // Safety: as in `session`.
    let made: Retained<ScriptAction> = unsafe { msg_send![super(this), init] };
    made.into()
}

/// A session object's name.
#[cfg(test)]
pub(super) fn session_name(object: &AnyObject) -> Option<String> {
    let session = object.downcast_ref::<ScriptSession>()?;
    Some(session.ivars().name.clone())
}

/// The request to show the session `object` stands for, when it is one.
pub(super) fn show_object(object: &AnyObject) -> Option<Request> {
    object.downcast_ref::<ScriptSession>().map(show)
}

fn show(session: &ScriptSession) -> Request {
    let SessionFields { id, name, .. } = session.ivars();
    Request::ShowSession {
        id: id.clone(),
        name: name.clone(),
    }
}

/// An action object's name, for `perform`.
pub(super) fn action_id(object: &AnyObject) -> Option<String> {
    let action = object.downcast_ref::<ScriptAction>()?;
    Some(action.ivars().id.clone())
}

/// `objects` as an autoreleased `NSArray`, for a getter's return.
fn array(objects: &[Retained<AnyObject>]) -> *mut AnyObject {
    let pointers: Vec<*const AnyObject> = objects.iter().map(Retained::as_ptr).collect();
    // Safety: `arrayWithObjects:count:` copies `count` live object pointers
    // and returns an autoreleased array.
    unsafe {
        msg_send![
            class!(NSArray),
            arrayWithObjects: pointers.as_ptr(),
            count: pointers.len()
        ]
    }
}

/// `NSApp.phuxScriptSessions`: every session the window lists.
extern "C-unwind" fn sessions(_: &AnyObject, _: Sel) -> *mut AnyObject {
    let listed = VIEW.with(|view| view.borrow().sessions.clone());
    let objects: Vec<_> = listed.iter().map(session).collect();
    array(&objects)
}

/// `NSApp.phuxScriptActions`: every action `perform` runs.
extern "C-unwind" fn all_actions(_: &AnyObject, _: Sel) -> *mut AnyObject {
    let objects: Vec<_> = actions().map(action).collect();
    array(&objects)
}

/// `NSApp.phuxScriptCurrentSession`: the session on screen, or nil.
extern "C-unwind" fn current_session(_: &AnyObject, _: Sel) -> *mut AnyObject {
    let current = VIEW.with(|view| {
        let view = view.borrow();
        let name = view.current.as_ref()?;
        view.sessions.iter().find(|s| &s.name == name).cloned()
    });
    current
        .map(|listed| session(&listed))
        .map_or(std::ptr::null_mut(), Retained::autorelease_return)
}

/// The getters `NSApplication` gains, by the sdef's `<cocoa key>`s.
type Getter = extern "C-unwind" fn(&AnyObject, Sel) -> *mut AnyObject;
const GETTERS: [(&CStr, Getter); 3] = [
    (c"phuxScriptSessions", sessions),
    (c"phuxScriptActions", all_actions),
    (c"phuxScriptCurrentSession", current_session),
];

/// Give `NSApplication` the sdef's element and property getters, once.
/// Apple's class, not Rune's: only names prefixed `phux`, and only where
/// it has none.
pub(super) fn install() {
    // Made now, before the loop runs: Cocoa scripting binds the sdef's
    // classes when it first reads it, and a class made later is unknown.
    let _ = (ScriptSession::class(), ScriptAction::class());
    let app: &AnyClass = class!(NSApplication);
    for (name, getter) in GETTERS {
        let selector = Sel::register(name);
        if app.instance_method(selector).is_some() {
            continue;
        }
        // Safety: each getter takes the receiver and selector and returns
        // an autoreleased object or nil, as the `@@:` encoding says; the
        // class lives for the process.
        unsafe {
            let imp: Imp = std::mem::transmute::<Getter, Imp>(getter);
            objc2::ffi::class_addMethod(
                std::ptr::from_ref(app).cast_mut(),
                selector,
                imp,
                c"@@:".as_ptr(),
            );
        }
    }
}

/// What `NSApplication`'s getter for `key` answers, called without the
/// shared application (tests don't run on the main thread).
#[cfg(test)]
pub(super) fn get(key: &CStr) -> Option<Retained<AnyObject>> {
    let (_, getter) = GETTERS.iter().find(|(name, _)| *name == key)?;
    let receiver = NSObject::new();
    let object = getter(&receiver, Sel::register(key));
    // Safety: the getter returned an autoreleased object or nil.
    unsafe { Retained::retain(object) }
}
