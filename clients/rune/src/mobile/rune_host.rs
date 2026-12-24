//! The phone's own answers under Rune's platform host ([`HostKind::Rune`]).
//!
//! On iOS a native host process drains [`super::take_requests`] after each
//! frame. Under Rune's host there is no such process: Rune already serves
//! copies, links opened with `Tx::open_url` and haptics itself, as long as
//! nothing takes them from the runtime first, and this module answers the
//! rest in-process, through the same `Desk` entry points the iOS host
//! calls ([`super::paste`], [`super::attach`]). The `App` built in
//! [`crate::handset`] drives it: [`poll`] after the desk's own poll, [`key`]
//! in front of the desk's keys and [`back`] for the system's Back.
//!
//! [`HostKind::Rune`]: super::HostKind::Rune

use rune::{BackGestureEvent, FileDialogOptions, FileHandle, Key, KeyEvent, Tx};

use super::State;
use crate::desk::NoticeKind;

/// The most pasteboard text one paste carries: what the iOS bridge carries.
const PASTE_LIMIT: usize = 1 << 20;

/// The largest file an attachment carries, as the iOS host's pickers.
const ATTACH_LIMIT: u64 = 48_000_000;

/// Answer the phone's pending system requests in-process. True when the
/// screen changed. Nothing under any other host.
pub(crate) fn serve(desk: &mut State, tx: &mut Tx) -> bool {
    if !desk.rune_hosted() {
        return false;
    }
    let keyboard = desk.phone_keyboard_dismissed();
    let paste = paste(desk, tx);
    let attach = attach(desk, tx);
    let links = links(desk, tx);
    // Android's font size, which the iOS host reports as a category.
    let text = desk.follow_observed_text_scale();
    keyboard | paste | attach | links | text
}

/// `App::on_focus`: Android's `onResume` and `onPause`.
///
/// Focus also goes while the app stays on screen (a permission dialog,
/// another app in split screen), so nothing irreversible happens here: a
/// closed tab keeps its Undo and a held answer its hold until the app is
/// hidden ([`visibility`]).
pub(crate) fn focus(desk: &mut State, focused: bool, tx: &mut Tx) {
    desk.connection.preedit = None;
    if let Some(native) = desk.native.as_mut() {
        native.active = focused;
    }
    desk.native_focus_changed(focused, tx);
    if !focused {
        // A finger still down will not be heard lifting, and no frame may
        // follow to tell the terminal it lost the keyboard.
        desk.phone_interrupted();
        desk.publish_native_focus_loss();
    }
    tx.instant();
}

/// `App::on_visibility`: Android's `onStart` and `onStop`.
///
/// Hidden, the app draws and polls no more, and Android may end it without
/// another word. Rune loses focus first and regains it last, so the link
/// starts back here, ahead of [`focus`].
pub(crate) fn visibility(desk: &mut State, visible: bool, tx: &mut Tx) {
    let now = std::time::SystemTime::now();
    let native = desk.native.as_mut();
    let away = native.and_then(|native| native.set_visible(visible, now));
    if visible {
        desk.resume_link(away);
    } else {
        desk.settle_before_leaving();
    }
    tx.instant();
}

/// A key, unless it is the `Key::Escape` Rune sends for a Back that leaves
/// the app ([`back`]): that one goes unconsumed, so Android leaves.
pub(crate) fn key(desk: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let leaving =
        (desk.native.as_mut()).is_some_and(|native| std::mem::take(&mut native.back_leaves));
    if leaving && event.key == Key::Escape {
        return false;
    }
    desk.key(event, tx)
}

/// Android's Back. Rune follows an unconsumed Back with `Key::Escape`, and
/// leaves the app when nothing consumes that.
///
/// Back closes what the app has open first: a sheet, a page, a menu, a
/// question, find or the palette take Rune's `Key::Escape` exactly as a
/// hardware Esc closes them, and an open composer closes here. With
/// nothing open, Back leaves the app and never reaches the terminal: an
/// edge swipe is navigation, and an Esc it typed would interrupt the agent
/// or editor running there. The key bar's Esc and a hardware Esc still
/// type it. The soft keyboard takes Back before the app while it is up.
pub(crate) fn back(desk: &mut State, event: BackGestureEvent, tx: &mut Tx) -> bool {
    if event != BackGestureEvent::Committed {
        return false;
    }
    if desk.modal().is_some() {
        return false;
    }
    if desk.active_composer().is_some() {
        desk.close_composer(tx);
        tx.instant();
        return true;
    }
    if let Some(native) = desk.native.as_mut() {
        native.back_leaves = true;
    }
    false
}

/// A command asked for the pasteboard: read the system clipboard and
/// answer as the iOS host does, a copied image for the attachment the paste
/// captured, else its text.
fn paste(desk: &mut State, tx: &mut Tx) -> bool {
    let Some(native) = desk.native.as_mut() else {
        return false;
    };
    if !std::mem::take(&mut native.paste_requested) {
        return false;
    }
    let Some(id) = native.attaching.front().map(|asked| asked.id) else {
        desk.say(NoticeKind::Error, "Paste expired; nothing was pasted.");
        return true;
    };
    tx.read_clipboard(move |desk: &mut State, content, tx| {
        let image = content.image().filter(|_| content.text().is_empty());
        match image {
            Some(image) => desk.attach_from_host(id, "png", Some(image.png().to_vec())),
            _ if content.text().is_empty() => {
                desk.say(NoticeKind::Error, "Nothing here can be pasted.");
            }
            _ if content.text().len() > PASTE_LIMIT => desk.paste_too_large(),
            _ => desk.paste_from_rune(id, content.text()),
        }
        tx.instant();
    });
    true
}

/// The paperclip asked for an attachment: the system's document picker,
/// each picked file answering the request it was opened for.
fn attach(desk: &mut State, tx: &mut Tx) -> bool {
    let Some(native) = desk.native.as_mut() else {
        return false;
    };
    if !std::mem::take(&mut native.attach_requested) {
        return false;
    }
    let Some(id) = native.attaching.front().map(|asked| asked.id) else {
        return false;
    };
    let options = FileDialogOptions {
        title: "Attach".to_owned(),
        ..FileDialogOptions::default()
    };
    tx.pick_files(options, move |desk: &mut State, picked, tx| {
        match picked {
            Ok(Some(files)) => {
                for file in files {
                    let extension = file.extension().unwrap_or_default().to_owned();
                    desk.attach_from_host(id, &extension, read(&file));
                }
            }
            // Cancelled: nothing was asked to arrive.
            Ok(None) => return,
            Err(error) => desk.say(NoticeKind::Error, format!("Not attached: {error}")),
        }
        tx.instant();
    });
    true
}

/// A picked file's bytes, or `None` past the limit or unreadable, which
/// [`State::attach_from_host`] says.
fn read(file: &FileHandle) -> Option<Vec<u8>> {
    if file.size().is_some_and(|size| size > ATTACH_LIMIT) {
        return None;
    }
    let bytes = file.read_bytes().ok()?;
    (u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= ATTACH_LIMIT).then_some(bytes)
}

/// Forwarded links the iOS host shows in its own browser. Rune's host has
/// no browser of its own: they open in the system's.
fn links(desk: &mut State, tx: &mut Tx) -> bool {
    let Some(native) = desk.native.as_mut() else {
        return false;
    };
    let urls = std::mem::take(&mut native.in_app_urls);
    let changed = !urls.is_empty();
    for url in urls {
        if let Err(error) = tx.open_url(&url) {
            desk.say(NoticeKind::Error, format!("Couldn't open {url}: {error}"));
        }
    }
    changed
}
