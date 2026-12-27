//! The spoken lead-in: only real host and folder names are taken.
use super::{Place, claude_line, lead_in};

fn places() -> Vec<Place> {
    vec![
        Place {
            name: "jamess-mac-mini".into(),
            here: true,
            folders: vec![
                "/Users/j/workspace/no-phux/phux".into(),
                "/Users/j/notes".into(),
            ],
        },
        Place {
            name: "powerhouse-1".into(),
            here: false,
            folders: vec!["/home/j/Workspace/tennis-app".into()],
        },
    ]
}

fn said(words: &str) -> (Option<String>, Option<String>, String) {
    lead_in(words, &places())
}

#[test]
fn host_and_folder_by_voice() {
    assert_eq!(
        said("On powerhouse in the tennis app, add a login screen"),
        (
            Some("powerhouse-1".into()),
            Some("/home/j/Workspace/tennis-app".into()),
            "add a login screen".into()
        )
    );
}

#[test]
fn folder_alone_and_filler_words() {
    assert_eq!(
        said("in phux and fix the soak test"),
        (
            None,
            Some("/Users/j/workspace/no-phux/phux".into()),
            "fix the soak test".into()
        )
    );
}

#[test]
fn a_folder_is_looked_for_on_the_named_host_only() {
    let (host, folder, task) = said("on powerhouse in notes tidy up");
    assert_eq!(host.as_deref(), Some("powerhouse-1"));
    assert_eq!(folder, None, "notes is on the mini, not powerhouse");
    assert_eq!(task, "in notes tidy up");
}

#[test]
fn a_task_that_only_sounds_like_a_place_is_left_whole() {
    assert_eq!(
        said("in the readme, fix the typo"),
        (None, None, "in the readme, fix the typo".into())
    );
    assert_eq!(
        said("fix the bug on powerhouse"),
        (None, None, "fix the bug on powerhouse".into())
    );
}

#[test]
fn a_name_is_itself_before_one_with_a_number() {
    let place = |name: &str| Place {
        name: name.into(),
        here: false,
        folders: vec!["/srv/web2".into(), "/srv/web".into()],
    };
    let (host, folder, _) = lead_in("on mini in web tidy up", &[place("mini-2"), place("mini")]);
    assert_eq!(host.as_deref(), Some("mini"));
    assert_eq!(folder.as_deref(), Some("/srv/web"));
}

#[test]
fn the_task_is_quoted_for_a_login_shell() {
    assert_eq!(claude_line("don't stop"), r"claude 'don'\''t stop'");
}
