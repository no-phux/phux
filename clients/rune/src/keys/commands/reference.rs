//! `docs/reference/app-keys.md`: the command table as a page, so the
//! shortcuts the docs teach cannot drift from the keys the app binds.
//! `RUNE_APP_KEYS_BLESS=1` rewrites it; `just docs-gen` does that.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::{COMMANDS, Chord, id};

/// The banner every generated reference page carries, naming this test.
const BANNER: &str = "<!--\n\
    GENERATED FILE - do not edit. A unit test in the desktop app\n\
    (`app_keys_reference_is_current`) byte-compares this page against the\n\
    app's command table and fails on any drift, so hand edits do not\n\
    survive. Regenerate with `just docs-gen`.\n\
    -->";

/// The repository root for this checkout.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A platform's chords as one table cell: the first is the one the app
/// shows; any after it work too.
fn cell(chords: &[Chord], label: fn(Chord) -> String) -> String {
    if chords.is_empty() {
        return "—".to_owned();
    }
    chords
        .iter()
        .map(|chord| format!("<kbd>{}</kbd>", label(*chord).replace('|', "\\|")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The page, the same on every platform.
fn render() -> String {
    let mut page = String::from(
        "# Desktop app shortcuts\n\n\
         Every command the phux desktop app has, with the name `[rune.keys]` binds it by \
         and its keys on macOS and on Linux.\n\n",
    );
    page.push_str(BANNER);
    page.push_str(
        "\n\nThe command palette (<kbd>⌘K</kbd>, or <kbd>Ctrl+Shift+K</kbd> on \
         Linux) finds every command by its title. To change a key, bind the \
         name in `[rune.keys]`; see [Key bindings](../keys.md#rune-shortcuts). \
         A dash means the command has no key until you bind one.\n\n\
         | Command | `[rune.keys]` name | macOS | Linux |\n\
         |---|---|---|---|\n",
    );
    for command in COMMANDS {
        let _ = writeln!(
            page,
            "| {} | `{}` | {} | {} |",
            command.label(),
            id(command.action),
            cell(command.mac, Chord::mac_label),
            cell(command.linux, Chord::linux_label),
        );
    }
    page
}

/// The `## In the desktop app` section of the getting-started page.
fn desktop_section(guide: &str) -> &str {
    let start = guide.find("## In the desktop app").unwrap_or(guide.len());
    let section = &guide[start..];
    let end = section
        .get(2..)
        .and_then(|rest| rest.find("\n## "))
        .map_or(section.len(), |at| at + 2);
    &section[..end]
}

/// The `<kbd>` chords inside a markdown section.
fn taught_chords(section: &str) -> Vec<String> {
    section
        .split("<kbd>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</kbd>").map(|(key, _)| key.to_owned()))
        .collect()
}

#[test]
fn app_keys_reference_is_current() {
    let path = repo_root().join("docs/reference/app-keys.md");
    let page = render();
    if std::env::var_os("RUNE_APP_KEYS_BLESS").is_some() {
        std::fs::write(&path, &page).expect("write the reference page");
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        on_disk == page,
        "docs/reference/app-keys.md does not match the command table; run `just docs-gen`"
    );
}

/// Every key the getting-started page teaches for the desktop app is one
/// the reference lists, so a rebound default cannot leave the guide wrong.
#[test]
fn getting_started_teaches_real_app_keys() {
    let guide =
        std::fs::read_to_string(repo_root().join("docs/getting-started.md")).expect("guide");
    let section = desktop_section(&guide);
    let taught = taught_chords(section);
    assert!(
        taught.len() >= 2,
        "the guide teaches the desktop app's macOS and Linux keys: {taught:?}"
    );
    assert!(
        section.contains("./reference/app-keys.md"),
        "the guide links to docs/reference/app-keys.md"
    );
    let page = render();
    for chord in taught {
        assert!(
            page.contains(&format!("<kbd>{chord}</kbd>")),
            "getting-started teaches {chord}, which no app command binds"
        );
    }
}

#[test]
fn desktop_section_isolates_only_its_own_chords() {
    let guide = "## Before\n<kbd>C-a</kbd>\n## In the desktop app\n\
                 Use <kbd>⌘K</kbd> or <kbd>Ctrl+Shift+K</kbd>.\n\
                 ## After\n<kbd>C-a</kbd>\n";
    assert_eq!(
        taught_chords(desktop_section(guide)),
        ["⌘K", "Ctrl+Shift+K"]
    );
    assert!(taught_chords(desktop_section("## Only other sections")).is_empty());
}
