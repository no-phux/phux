//! Pictures and files a person hands to a program: each goes to its computer
//! a piece at a time, and its path into the program that it was picked for. A
//! connection that breaks goes on with the piece that has no answer; the
//! server knows a piece that it has already.

use std::time::{Duration, SystemTime};

use phux_client::blocks::{State, Upload};
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::PUT;
use phux_protocol::v2::server::ToClient;

use super::Server;
use super::given::{Place, What};

/// The most bytes of a piece: a second on a slow line, and what is typed
/// waits behind it.
pub(super) const PIECE: usize = 128 * 1024;

/// How long a file waits for a computer that is away. The program it is for
/// is looked at as long, and typing for it waits no longer either.
const WAITS: Duration = Duration::from_mins(2);

/// One on its way.
#[derive(Debug)]
pub(super) struct File {
    to: Place,
    upload: Upload,
    /// When something of it was last sent or answered, on a clock that goes on
    /// while the phone sleeps.
    since: SystemTime,
}

impl File {
    fn waited_too_long(&self) -> bool {
        let waited = self.since.elapsed().unwrap_or_else(|back| back.duration());
        waited >= WAITS
    }
}

impl Server {
    /// Send a file, and its path to the program at `to`.
    pub(crate) fn send_file(&mut self, to: Place, extension: &str, data: Vec<u8>) {
        self.stays();
        let upload = Upload::new(extension.to_owned(), data.into()).in_pieces_of(PIECE);
        let since = SystemTime::now();
        self.files.push_back(File { to, upload, since });
        self.push_file();
    }

    pub(crate) fn sends_files(&self) -> bool {
        !self.files.is_empty()
    }

    /// Send the next piece of the first, unless one is on its way.
    fn push_file(&mut self) {
        if self.piece.is_some() {
            return;
        }
        if let Some(file) = self.files.front_mut() {
            let asks = file.upload.asks();
            self.piece = self.computer.call(wire::Target::Host, PUT, asks);
            if self.piece.is_some() {
                file.since = SystemTime::now();
            }
        }
    }

    /// Give up the files that wait for a computer that takes nothing more, and
    /// each that waited too long for one that is away. `say` and `place` as in
    /// [`Self::hear_file`].
    pub(super) fn give_up_files(&mut self, place: &str, say: &mut Vec<String>) {
        if self.files.is_empty() {
            return;
        }
        let before = self.files.len();
        let why = match self.computer.state() {
            State::Here(_) => return,
            State::Refused(why) => {
                self.files.clear();
                why
            }
            State::Old => {
                self.files.clear();
                "only an older server is there".to_owned()
            }
            State::Looking { .. } => {
                self.files.retain(|file| !file.waited_too_long());
                "the computer did not come back in time".to_owned()
            }
        };
        match before - self.files.len() {
            0 => {}
            1 => say.push(format!("Not sent{place}: {why}")),
            many => say.push(format!("{many} files not sent{place}: {why}")),
        }
    }

    #[cfg(test)]
    pub(crate) fn sent_file_at(&mut self, since: SystemTime) {
        self.files[0].since = since;
    }

    /// The connection is another one: nobody answers for the piece that was
    /// on its way.
    pub(super) fn push_file_again(&mut self) {
        self.piece = None;
        self.push_file();
    }

    /// Take an answer about a piece. `false`: it is not about one.
    /// `say` gets why it did not work. `place` names this computer.
    pub(super) fn hear_file(
        &mut self,
        message: &ToClient,
        place: &str,
        say: &mut Vec<String>,
    ) -> bool {
        let (number, went) = match message {
            ToClient::BlockResult(answer) => (Some(answer.request_id), Ok(&answer.result)),
            ToClient::Failed(failed) => (failed.request_id, Err(failed.message.clone())),
            _ => return false,
        };
        if number.is_none() || number != self.piece {
            return false;
        }
        self.piece = None;
        let Some(mut file) = self.files.pop_front() else {
            return true;
        };
        let took = |answer| file.upload.answered(answer).map_err(|why| why.to_string());
        match went.and_then(took) {
            Ok(None) => self.files.push_front(file),
            Ok(Some(path)) => self.put_path(&file.to, &path),
            Err(why) => say.push(format!("Not sent{place}: {why}")),
        }
        self.push_file();
        true
    }

    fn put_path(&mut self, to: &Place, path: &str) {
        let word = crate::desk::attach::quoted(std::path::Path::new(path));
        let paste = super::given::paste(&format!("{word} "));
        self.put_into(What::Paste, to, &[paste]);
    }
}
