//! Which installed app an update belongs to.
use super::desktop::{APP, BUILD, Tested, seed_app};
use super::*;
use crate::commands::update::desktop;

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
