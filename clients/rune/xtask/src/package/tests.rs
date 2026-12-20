//! The names a macOS release ships its app under. `cargo xtask package`, the
//! signing script and the release action each hold one part of it, and only a
//! tagged release runs all three.
use std::path::Path;

use anyhow::Result;

use super::{APP, ARCHIVED_APP, signing_input};

fn read(file: &str) -> Result<String> {
    Ok(std::fs::read_to_string(crate::paths::repo().join(file))?)
}

/// Installed apps unpack `Phux Rune.app` from the zip and nothing else, and
/// the published zip is the signing script's, not the one `package` wrote.
#[test]
fn the_signed_zip_holds_the_name_installed_apps_unpack() -> Result<()> {
    assert_eq!(
        signing_input(Path::new("/tmp/app")),
        Path::new("/tmp/app/Phux Rune.app")
    );
    assert_eq!(ARCHIVED_APP, "Phux Rune.app");
    // The script names the zip's member after the directory it is given.
    let signing = read("packaging/sign-macos-desktop.sh")?;
    assert!(signing.contains(r#"ditto -c -k --norsrc --keepParent "$app" "$archive""#));
    // The action gives it the directory `package` left: by that name, or
    // whichever bundle is in APP_DIR.
    let action = read(".github/actions/rune-host/action.yml")?;
    assert!(
        action.contains(r#"cargo xtask package "$version" "$RUNNER_TEMP/dist" "$RUNNER_TEMP/app""#)
    );
    let named = format!(r#"sign-macos-desktop.sh "$RUNNER_TEMP/app/{ARCHIVED_APP}""#);
    let found = r#"find "$RUNNER_TEMP/app" -maxdepth 1 -name 'Phux*.app'"#;
    assert!(action.contains(&named) || action.contains(found));
    assert!(!action.contains(&format!("$RUNNER_TEMP/app/{APP}")));
    Ok(())
}

/// The download is not the updater's archive: it shows the app's own name.
#[test]
fn the_download_image_names_the_app_by_its_bundle_name() -> Result<()> {
    let signing = read("packaging/sign-macos-desktop.sh")?;
    assert!(signing.contains(r#"plutil -extract CFBundleName raw "$app/Contents/Info.plist""#));
    assert!(signing.contains(r#"ditto "$app" "$work/stage/$name.app""#));
    assert!(signing.contains(r#"hdiutil create -volname "$name""#));
    let plist = read("clients/rune/packaging/Info.plist")?;
    let name = plist
        .split_once("<key>CFBundleName</key>")
        .and_then(|(_, rest)| rest.split_once("<string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map(|(name, _)| name);
    assert_eq!(name.map(|name| format!("{name}.app")).as_deref(), Some(APP));
    Ok(())
}
