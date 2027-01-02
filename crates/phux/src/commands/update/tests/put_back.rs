//! An update of the desktop app that the power ended between its two renames.
use super::desktop::{APP, Tested, program, seed_app};
use super::*;
use crate::commands::update::desktop::{find, put_back};

/// What such an update leaves in `place`: no app, and `marker`'s aside.
pub(super) fn cut_off(place: &Path, staging: &str, marker: &str) -> std::io::Result<PathBuf> {
    let bundle = place.join(staging).join("kept");
    fs::create_dir_all(&bundle)?;
    fs::write(bundle.join("phux"), "blood.cli")?;
    fs::rename(seed_app(place, marker, "blood.x")?, bundle.join("app"))?;
    Ok(place.join(staging))
}

#[test]
fn an_app_left_aside_by_a_power_failure_comes_back() -> Tested {
    let place = tempfile::tempdir()?;
    let left = cut_off(place.path(), ".phux-update-7-7", "mine")?;
    assert_eq!(find(place.path()), None);
    let app = put_back(place.path()).ok_or("not put back")?;
    assert_eq!(find(place.path()), Some(app.clone()));
    assert_eq!(program(&app)?, "mine\n");
    assert!(!left.exists());
    assert_eq!(put_back(place.path()), None);
    Ok(())
}

#[test]
fn an_app_that_is_there_is_never_replaced_by_one_left_aside() -> Tested {
    let place = tempfile::tempdir()?;
    let left = cut_off(place.path(), ".phux-update-7-7", "left")?;
    let app = seed_app(place.path(), "present", "blood.y")?;
    assert_eq!(put_back(place.path()), None);
    assert_eq!(program(&app)?, "present\n");
    // Neither is something else of that name.
    fs::remove_dir_all(&app)?;
    std::os::unix::fs::symlink("nowhere", &app)?;
    assert_eq!(put_back(place.path()), None);
    assert!(left.join("kept/app").is_dir());
    Ok(())
}

#[test]
fn only_a_whole_app_in_a_directory_of_an_update_comes_back() -> Tested {
    let place = tempfile::tempdir()?;
    let elsewhere = tempfile::tempdir()?;
    assert_eq!(put_back(&place.path().join("missing")), None);
    let other = cut_off(elsewhere.path(), ".phux-update-7-7", "other")?;
    std::os::unix::fs::symlink(&other, place.path().join(".phux-update-1-1"))?;
    let linked = place.path().join(".phux-update-2-2");
    fs::create_dir(&linked)?;
    std::os::unix::fs::symlink(other.join("kept"), linked.join("kept"))?;
    fs::create_dir_all(place.path().join(".phux-update-3-3/kept/app"))?;
    cut_off(place.path(), "unrelated", "unrelated")?;
    assert_eq!(put_back(place.path()), None);
    assert!(!place.path().join(APP).exists());
    Ok(())
}
