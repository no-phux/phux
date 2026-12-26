//! Which installed app an update belongs to.
use super::desktop::{APP, BUILD, Tested, seed_app};
use super::*;
use crate::commands::update::desktop::{self, Desktop};

#[test]
fn an_app_is_found_only_where_it_names_its_build() -> Tested {
    let scratch = tempfile::tempdir()?;
    assert_eq!(desktop::find(scratch.path()), None);
    let app = seed_app(scratch.path(), "app", "blood.x")?;
    assert_eq!(desktop::find(scratch.path()), Some(app.clone()));
    let elsewhere = tempfile::tempdir()?;
    std::os::unix::fs::symlink(&app, elsewhere.path().join(APP))?;
    assert_eq!(desktop::find(elsewhere.path()), None);
    fs::remove_file(app.join(BUILD))?;
    assert_eq!(desktop::find(scratch.path()), None);
    Ok(())
}

/// `--applications-dir` puts it anywhere.
#[test]
fn an_app_is_found_where_the_installer_noted_that_it_put_it() -> Tested {
    let scratch = tempfile::tempdir()?;
    let (bin, place) = (scratch.path().join("bin"), scratch.path().join("my apps"));
    fs::create_dir_all(&bin)?;
    let app = seed_app(&place, "app", "blood.x")?;
    let usual = desktop::places(None);
    assert_eq!(desktop::places(Some(&bin)), usual);
    let note = bin.join(".phux-blood-app");
    fs::write(&note, format!("{}\n", place.display()))?;
    assert_eq!(desktop::installed(Some(&bin)), Some(app.clone()));
    let installer = include_str!("../../../../../../scripts/install.sh");
    assert!(installer.contains("/.phux-blood-app\""));
    // Once it is removed, the app of another install is not taken for it.
    fs::remove_dir_all(&app)?;
    assert_eq!(desktop::places(Some(&bin)), [place]);
    assert_eq!(desktop::installed(Some(&bin)), None);
    // A note that is no place says nothing.
    fs::write(&note, "my apps\n")?;
    assert_eq!(desktop::places(Some(&bin)), usual);
    Ok(())
}

/// A test has a `HOME` of its own, and the app in `/Applications` is still the person's.
#[test]
#[cfg(target_os = "macos")]
fn a_home_that_is_not_the_accounts_reaches_no_shared_app() {
    let (account, other) = (Path::new("/Users/p"), Path::new("/tmp/h"));
    let shared = Path::new("/Applications").to_path_buf();
    let places = |home| desktop::usual_places(Some(home), Some(account));
    assert_eq!(places(account), [shared, account.join("Applications")]);
    assert_eq!(places(other), [other.join("Applications")]);
    let unknown = desktop::usual_places(Some(other), None);
    assert_eq!(unknown, [other.join("Applications")]);
}

#[test]
fn an_app_that_is_left_alone_is_named_with_the_way_to_take_it_over() {
    let left = Desktop::LeftAlone(PathBuf::from("/Applications"));
    let line = left.line();
    assert!(line.contains("Phux Blood in /Applications"), "{line}");
    assert!(line.contains("--applications-dir /Applications"), "{line}");
    let said = serde_json::json!({"result": "left_alone", "detail": "/Applications"});
    assert_eq!(left.document(), said);
}
