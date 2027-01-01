//! The words that the program was given.

use std::ffi::OsString;

/// What is left of them. They are from phux, so they are few and exact.
pub(super) struct Words {
    form: String,
    left: Vec<String>,
}

impl Words {
    /// `None` without a form, or where one is no text: that is for the edge.
    pub(super) fn of(given: &[OsString]) -> Option<Self> {
        let mut words = given.iter().map(|word| word.to_str().map(str::to_owned));
        Some(Self {
            form: words.next()??,
            left: words.collect::<Option<_>>()?,
        })
    }

    pub(super) fn first(&self) -> &str {
        &self.form
    }

    pub(super) fn second(&self) -> String {
        self.left.first().cloned().unwrap_or_default()
    }

    /// The value behind `name`.
    pub(super) fn value(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(at) = self.left.iter().position(|word| word == name) else {
            return Ok(None);
        };
        if at + 1 == self.left.len() {
            return Err(format!("`{name}` needs a value"));
        }
        self.left.remove(at);
        Ok(Some(self.left.remove(at)))
    }

    /// The value behind `name`, which has to be there.
    pub(super) fn needs(&mut self, name: &str) -> Result<String, String> {
        self.value(name)?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("`{}` needs `{name}`", self.form))
    }

    /// Whether `name` is there. After every [`Self::value`], which may be that word.
    pub(super) fn is(&mut self, name: &str) -> bool {
        let at = self.left.iter().position(|word| word == name);
        at.map(|at| self.left.remove(at)).is_some()
    }

    /// The one word that is left, which names `what`. Behind `--` it may look like
    /// a flag.
    pub(super) fn one(mut self, what: &str) -> Result<String, String> {
        if self.left.first().is_some_and(|word| word == "--") {
            self.left.remove(0);
        } else if let Some(flag) = self.left.iter().find(|word| word.starts_with('-')) {
            return Err(format!("`{flag}` is not known to `{}`", self.form));
        }
        match self.left.pop() {
            Some(word) if self.left.is_empty() && !word.is_empty() => Ok(word),
            _ => Err(format!("`{}` needs {what}, and nothing else", self.form)),
        }
    }

    /// Nothing may be left.
    pub(super) fn end(self) -> Result<(), String> {
        match self.left.first() {
            None => Ok(()),
            Some(word) => Err(format!("`{word}` is not known to `{}`", self.form)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Words;

    fn words(all: &[&str]) -> Words {
        let mut all = all.iter().map(|word| (*word).to_owned());
        Words {
            form: all.next().unwrap_or_default(),
            left: all.collect(),
        }
    }

    #[test]
    fn each_word_is_taken_once_and_none_is_left() {
        let mut given = words(&[
            "pipe",
            "--ssh",
            "box",
            "--remote-phux",
            "--start",
            "--start",
        ]);
        assert_eq!(given.needs("--ssh").as_deref(), Ok("box"));
        let phux = given.value("--remote-phux");
        assert_eq!(phux, Ok(Some("--start".to_owned())));
        assert!(given.is("--start") && !given.is("--start"));
        assert_eq!(given.end(), Ok(()));
    }

    #[test]
    fn what_is_missing_or_too_much_is_named() {
        assert!(words(&["pipe", "--ssh"]).needs("--ssh").is_err());
        assert!(words(&["pipe", "--ssh", ""]).needs("--ssh").is_err());
        assert!(words(&["pipe"]).needs("--ssh").is_err());
        assert!(words(&["start"]).one("a computer").is_err());
        assert!(words(&["start", "a", "b"]).one("a computer").is_err());
        assert_eq!(words(&["start", "a"]).one("a computer").as_deref(), Ok("a"));
        assert!(words(&["start", "-a"]).one("a computer").is_err());
        let dashed = words(&["start", "--", "-a"]).one("a computer");
        assert_eq!(dashed.as_deref(), Ok("-a"));
        let ended = words(&["pipe", "--new"]).end();
        assert!(ended.is_err_and(|why| why.contains("--new")));
    }
}
