//! Files on a prompt: an image pasted from the clipboard, and files pasted,
//! dropped on the pane or chosen with session-view's `+`. Each file is read
//! off the window's thread, checked against the caps below, shown as one
//! of session-view's chips, and sent inside the prompt's own request (a
//! `data:` URL, as OpenCode's API takes a file) to the OpenCode server the
//! pane already writes to. Nothing else receives them, and nothing is kept
//! once the prompt has gone.

#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::path::Path;
use std::path::PathBuf;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::sync::mpsc::{Receiver, Sender, channel};

use opencode_kit::model::{Attachment, ModelInputs, ModelRef};
use opencode_kit::prompt::FileInput;
use session_view::composer::attachments as kit;
use session_view::pickers::PickerHost as _;

use crate::desk::Desk;
use crate::features::opencode::why::Unattached;

/// The most files one prompt carries.
pub(in crate::features::opencode) const MOST_FILES: usize = 10;
/// The most one file may weigh, in MB: OpenCode's own limit for a file
/// that travels inside a prompt.
pub(in crate::features::opencode) const MOST_MB: usize = 20;
/// The most one prompt's files may weigh together, in MB.
pub(in crate::features::opencode) const TOGETHER_MB: usize = 30;

const MB: usize = 1 << 20;
const _: () = assert!(MOST_MB * MB == kit::MAX_BYTES, "OpenCode's limit moved");

/// One batch of files read for a session.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) struct Read {
    session: String,
    model: FileModel,
    files: Vec<Result<Attachment, Unattached>>,
}

/// Where batches read off the window's thread land.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) struct Reads {
    to: Sender<Read>,
    from: Receiver<Read>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Default for Reads {
    fn default() -> Self {
        let (to, from) = channel();
        Self { to, from }
    }
}

/// A file from disk, read whole when it is one the prompt can carry.
/// Blocks: off the window's thread only.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn load(path: &Path) -> Result<Attachment, Unattached> {
    let name = kit::name_of(path);
    let unreadable = || Unattached::Unreadable(name.clone());
    let meta = std::fs::metadata(path).map_err(|_| unreadable())?;
    if meta.is_dir() {
        return Err(Unattached::Folder(name));
    }
    let fits = usize::try_from(meta.len()).is_ok_and(|len| len <= kit::MAX_BYTES);
    if !fits {
        return Err(Unattached::TooBig(name));
    }
    let head = kit::head(path).map_err(|_| unreadable())?;
    let mime = kit::mime_for(path, &head);
    if mime == "application/octet-stream" {
        return Err(Unattached::Kind(name));
    }
    let bytes = std::fs::read(path).map_err(|_| unreadable())?;
    if bytes.len() > kit::MAX_BYTES {
        return Err(Unattached::TooBig(name));
    }
    Ok(Attachment {
        mime: mime.to_owned(),
        name,
        bytes: bytes.into(),
        media: None,
    })
}

/// Read `paths` for the session in front, off the window's thread; they
/// join its prompt as they land (`drain`). False when nothing in front
/// takes files.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(in crate::features::opencode) fn paths(desk: &Desk, paths: &[PathBuf]) -> bool {
    let oc = &desk.features.opencode;
    let writes = oc
        .front
        .as_ref()
        .is_some_and(|front| super::writable(desk, front));
    let Some(session) = oc.active.clone().filter(|_| writes) else {
        return false;
    };
    let to = oc.compose.reads.to.clone();
    let model = FileModel::picked(desk, &desk.selection().model);
    let wake = oc.waker.clone();
    let paths = paths.to_vec();
    std::thread::Builder::new()
        .name("opencode-attach".to_owned())
        .spawn(move || {
            let files = paths.iter().map(|p| load(p)).collect();
            let _ = to.send(Read {
                session,
                model,
                files,
            });
            if let Some(wake) = wake {
                wake();
            }
        })
        .is_ok()
}

/// Files are read only on the desktop.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(in crate::features::opencode) const fn paths(_desk: &Desk, _paths: &[PathBuf]) -> bool {
    false
}

/// Each poll: what was read joins its session's prompt, and the first
/// file that couldn't says why. True when any landed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn drain(desk: &mut Desk) -> bool {
    let reads: Vec<Read> = desk
        .features
        .opencode
        .compose
        .reads
        .from
        .try_iter()
        .collect();
    let landed = !reads.is_empty();
    for read in reads {
        let mut why = None;
        for file in read.files {
            if let Err(no) = file.and_then(|a| admit(desk, &read.session, &read.model, a)) {
                why.get_or_insert(no);
            }
        }
        say(desk, &read.session, why.as_ref());
    }
    landed
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) const fn drain(_desk: &mut Desk) -> bool {
    false
}

/// `a` onto `session`'s prompt, or why not.
fn admit(
    desk: &mut Desk,
    session: &str,
    model: &FileModel,
    a: Attachment,
) -> Result<(), Unattached> {
    let held = desk.features.opencode.compose.attached.files(session);
    if held.iter().any(|f| f.bytes == a.bytes) {
        return Err(Unattached::Again(a.name));
    }
    if held.len() >= MOST_FILES {
        return Err(Unattached::TooMany);
    }
    if a.bytes.len() > kit::MAX_BYTES {
        return Err(Unattached::TooBig(a.name));
    }
    let together: usize = held.iter().map(|f| f.bytes.len()).sum();
    if together + a.bytes.len() > TOGETHER_MB * MB {
        return Err(Unattached::TooMuch(a.name));
    }
    if let Some(why) = model.refusal(&a) {
        return Err(why);
    }
    let compose = &mut desk.features.opencode.compose;
    compose.attached.add_file(session, a);
    Ok(())
}

/// Resolve while the target is in front: even the same provider and model
/// IDs can have different capabilities in another session's catalog.
struct FileModel {
    name: String,
    inputs: ModelInputs,
}

impl FileModel {
    fn picked(desk: &Desk, picked: &ModelRef) -> Self {
        let pk = desk.pickers();
        let inputs = pk
            .catalog
            .models
            .find_ref(&picked.provider, &picked.id)
            .map_or(ModelInputs::EMPTY, |model| model.inputs);
        Self {
            name: pk.model_name(picked),
            inputs,
        }
    }

    fn refusal(&self, a: &Attachment) -> Option<Unattached> {
        // A model that doesn't advertise its inputs keeps every file.
        if self.inputs.is_empty() {
            return None;
        }
        let what = if a.is_image() && !self.inputs.contains("image") {
            "images"
        } else if a.mime == "application/pdf" && !self.inputs.contains("pdf") {
            "PDFs"
        } else {
            return None;
        };
        Some(Unattached::Model {
            what,
            model: self.name.clone(),
        })
    }
}

/// Say why a file didn't join `session`'s prompt, or clear what was said.
fn say(desk: &mut Desk, session: &str, why: Option<&Unattached>) {
    let note = &mut desk.features.opencode.compose.note;
    match why {
        Some(why) => note.insert(session.to_owned(), why.sentence()),
        None => note.remove(session),
    };
}

/// A pasted image onto the prompt in front.
pub(super) fn paste(desk: &mut Desk, a: Attachment) -> bool {
    let writes = desk
        .features
        .opencode
        .front
        .as_ref()
        .is_some_and(|front| super::writable(desk, front));
    let Some(session) = desk.features.opencode.active.clone().filter(|_| writes) else {
        return false;
    };
    let model = FileModel::picked(desk, &desk.selection().model);
    let why = admit(desk, &session, &model, a).err();
    say(desk, &session, why.as_ref());
    true
}

/// Check the whole prompt before taking anything. `picked_choice` omits
/// the model when the session already runs with the displayed selection.
pub(super) fn take(
    desk: &mut Desk,
    session: &str,
    picked: Option<&ModelRef>,
) -> Option<(Vec<FileInput>, Vec<Attachment>)> {
    let held = desk.features.opencode.compose.attached.files(session);
    if !held.is_empty() {
        let model = picked.map_or_else(
            || FileModel::picked(desk, &desk.selection().model),
            |model| FileModel::picked(desk, model),
        );
        if let Some(why) = held.iter().find_map(|a| model.refusal(a)) {
            say(desk, session, Some(&why));
            return None;
        }
    }
    let (files, _) = desk.features.opencode.compose.attached.take(session);
    Some((opencode_kit::prompt::attachment_inputs(&files), files))
}
