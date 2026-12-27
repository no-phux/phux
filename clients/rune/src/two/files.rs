//! Pictures and files a person hands to a program: each goes to its computer
//! a piece at a time, and its path into the program that it was picked for. A
//! connection that breaks goes on with the piece that has no answer; the
//! server knows a piece that it has already.

use phux_client::blocks::Upload;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::PUT;
use phux_protocol::v2::server::ToClient;

use super::Two;
use super::given::{Place, What};

/// One on its way.
#[derive(Debug)]
pub(super) struct File {
    to: Place,
    upload: Upload,
}

impl Two {
    /// Send a file, and its path to the program at `to`.
    pub(crate) fn send_file(&mut self, to: Place, extension: &str, data: Vec<u8>) {
        let upload = Upload::new(extension.to_owned(), data.into());
        self.files.push_back(File { to, upload });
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
        if let Some(file) = self.files.front() {
            let asks = file.upload.asks();
            self.piece = self.computer.call(wire::Target::Host, PUT, asks);
        }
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
