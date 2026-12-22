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

/// `perform` takes an action's name or its title, in any case, with or
/// without its ellipsis; anything else is the script's error.
#[test]
fn an_action_is_named_by_its_name_or_title() {
    for name in ["split-right", "Split Right", "split right", " SPLIT RIGHT "] {
        assert_eq!(action_named(name), Ok(Shortcut::SplitRight), "{name}");
    }
    assert_eq!(action_named("Popup"), Ok(Shortcut::Popup), "Popup…");
    assert_eq!(action_named("popup..."), Ok(Shortcut::Popup));
    assert_eq!(
        action_named("nope"),
        Err("No phux action is called nope.".to_owned())
    );
    // Only what the palette offers: the hidden tab chords aren't actions.
    assert!(action_named("tab-1").is_err());
    let ids: Vec<String> = actions().map(crate::keys::Command::id).collect();
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "action names are unique");
}

/// The sdef's classes, keys and codes are the ones the code reads: its
/// commands' and objects' `<cocoa class>` names, the application's
/// `<cocoa key>`s, and the Info.plist entries that load it.
#[test]
fn the_sdef_names_what_the_code_reads() {
    let sdef = include_str!("../../../../packaging/phux.sdef");
    let classes = [
        "PhuxRuneRunCommand",
        "PhuxRuneNewSessionCommand",
        "PhuxRuneShowCommand",
        "PhuxRunePerformCommand",
        "PhuxRuneScriptSession",
        "PhuxRuneScriptAction",
        "NSApplication",
        "NSCountCommand",
        "NSExistsCommand",
    ];
    for class in classes {
        assert!(
            sdef.contains(&format!("<cocoa class=\"{class}\"/>")),
            "{class}"
        );
    }
    let keys = [
        "folder",
        "name",
        "phuxScriptSessions",
        "phuxScriptActions",
        "phuxScriptCurrentSession",
        "uniqueID",
        "isCurrent",
    ];
    for key in keys {
        assert!(sdef.contains(&format!("<cocoa key=\"{key}\"/>")), "{key}");
    }
    // No `open`: the open-documents event stays Rune's (see the sdef).
    assert!(!sdef.contains("aevtodoc"));
    let plist = include_str!("../../../../packaging/Info.plist");
    assert!(plist.contains("<key>OSAScriptingDefinition</key>\n\t<string>phux.sdef</string>"));
    assert!(plist.contains("<key>NSAppleScriptEnabled</key>\n\t<true/>"));
}

/// Every `<cocoa class>` the sdef names for a command or an object of
/// phux's own is one the code makes.
#[cfg(target_os = "macos")]
#[test]
fn every_phux_cocoa_class_in_the_sdef_is_made() {
    let sdef = include_str!("../../../../packaging/phux.sdef");
    let made: Vec<&str> = mac::COMMANDS
        .iter()
        .map(|(name, _)| name.to_str().unwrap_or_default())
        .chain(["PhuxRuneScriptSession", "PhuxRuneScriptAction"])
        .collect();
    for named in sdef.split("<cocoa class=\"").skip(1) {
        let class = named.split('"').next().unwrap_or_default();
        if class.starts_with("NS") {
            continue;
        }
        assert!(made.contains(&class), "{class} is named but never made");
    }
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
    let perform = |command: &AnyObject| {
        // Safety: the method the class added.
        let _: *mut AnyObject = unsafe { msg_send![command, performDefaultImplementation] };
    };
    let run = make(c"PhuxRuneRunCommand");
    perform(&run);
    assert_eq!(
        error(&run),
        (
            -2700,
            Some("Give run command a command line to run.".to_owned())
        )
    );
    // With no window registered it can't be done, and says so rather
    // than reporting success.
    let show = make(c"PhuxRuneShowCommand");
    perform(&show);
    assert_eq!(
        error(&show),
        (-2700, Some("phux has no window to do that in.".to_owned()))
    );
    let named = |command: &AnyObject, text: &str| {
        let text = NSString::from_str(text);
        // Safety: `NSScriptCommand`'s documented setter.
        unsafe {
            let _: () = msg_send![command, setDirectParameter: &*text];
        }
    };
    let nope = make(c"PhuxRunePerformCommand");
    named(&nope, "nope");
    perform(&nope);
    assert_eq!(
        error(&nope),
        (-2700, Some("No phux action is called nope.".to_owned()))
    );
    // A real action is read, then needs the window like any command.
    let split = make(c"PhuxRunePerformCommand");
    named(&split, "Split Right");
    perform(&split);
    assert_eq!(
        error(&split),
        (-2700, Some("phux has no window to do that in.".to_owned()))
    );
}

/// The application's elements, in process: `NSApplication` gains the
/// sdef's keys, which answer from what the window published with objects
/// that answer `name`, `uniqueID` and a reference by id.
#[cfg(target_os = "macos")]
#[test]
#[allow(unsafe_code)]
fn the_application_lists_the_published_sessions() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    // Installing twice adds nothing twice.
    objects::install();
    objects::install();
    let app = class!(NSApplication);
    for key in [
        c"phuxScriptSessions",
        c"phuxScriptActions",
        c"phuxScriptCurrentSession",
    ] {
        let selector = objc2::runtime::Sel::register(key);
        assert!(app.instance_method(selector).is_some(), "{key:?}");
    }
    publish(View {
        sessions: vec![
            Session {
                id: "1".to_owned(),
                name: "work".to_owned(),
            },
            Session {
                id: "7".to_owned(),
                name: "qual-as".to_owned(),
            },
        ],
        current: Some("qual-as".to_owned()),
    });
    let get = |object: &AnyObject, key: &str| -> Option<Retained<AnyObject>> {
        let key = NSString::from_str(key);
        // Safety: key-value coding on the app or one of its objects.
        unsafe { msg_send![object, valueForKey: &*key] }
    };
    let text = |object: &AnyObject, key: &str| -> String {
        let value = get(object, key).expect("a value");
        value.downcast_ref::<NSString>().expect("text").to_string()
    };
    let sessions = objects::get(c"phuxScriptSessions").expect("sessions");
    // Safety: an `NSArray`'s getters.
    let names: Vec<String> = unsafe {
        let count: usize = msg_send![&*sessions, count];
        (0..count)
            .map(|index| {
                let session: Retained<AnyObject> = msg_send![&*sessions, objectAtIndex: index];
                text(&session, "name")
            })
            .collect()
    };
    assert_eq!(names, ["work", "qual-as"]);
    let current = objects::get(c"phuxScriptCurrentSession").expect("current");
    assert_eq!(text(&current, "name"), "qual-as");
    assert_eq!(text(&current, "uniqueID"), "7");
    let shown = objects::show_object(&current);
    assert!(
        matches!(&shown, Some(Request::ShowSession { id, name }) if !id.is_empty() && name == "qual-as"),
        "{shown:?}"
    );
    // A reference needs the application's class from a loaded dictionary,
    // which only the bundle has; where Cocoa scripting knows it, the
    // reference is by id among the application's sessions.
    if let Some(reference) = get(&current, "objectSpecifier") {
        assert_eq!(text(&reference, "uniqueID"), "7");
        assert_eq!(text(&reference, "key"), "phuxScriptSessions");
    }
    let actions = objects::get(c"phuxScriptActions").expect("actions");
    // Safety: as above.
    let first: Retained<AnyObject> = unsafe { msg_send![&*actions, firstObject] };
    let id = objects::action_id(&first).expect("an action");
    assert_eq!(
        action_named(&id).ok(),
        crate::keys::COMMANDS.first().map(|c| c.action)
    );
    publish(View::default());
    assert!(objects::get(c"phuxScriptCurrentSession").is_none());
}
