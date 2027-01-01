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
        let Some(at) = self.left[..self.flags()]
            .iter()
            .position(|word| word == name)
        else {
            return Ok(None);
        };
        if at + 1 >= self.flags() {
            return Err(format!("`{name}` needs a value"));
        }
        self.left.remove(at);
        Ok(Some(self.left.remove(at)))
    }

    /// The number behind `name`.
    pub(super) fn number<T: std::str::FromStr>(&mut self, name: &str) -> Result<Option<T>, String> {
        self.value(name)?
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| format!("`{name}` needs a number"))
            })
            .transpose()
    }

    /// The value behind `name`, which has to be there.
    pub(super) fn needs(&mut self, name: &str) -> Result<String, String> {
        self.value(name)?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("`{}` needs `{name}`", self.form))
    }

    /// Whether `name` is there. After every [`Self::value`], which may be that word.
    pub(super) fn is(&mut self, name: &str) -> bool {
        let flags = &self.left[..self.flags()];
        let at = flags.iter().position(|word| word == name);
        at.map(|at| self.left.remove(at)).is_some()
    }

    /// What the next word asks, and what is behind it.
    pub(super) fn next(mut self) -> Result<(String, Self), String> {
        if self.left.is_empty() {
            return Err(format!("`{}` needs to be told what to do", self.form));
        }
        let verb = self.left.remove(0);
        self.form = format!("{} {verb}", self.form);
        Ok((verb, self))
    }

    /// The one word that is left, if there is one.
    pub(super) fn at_most_one(self, what: &str) -> Result<Option<String>, String> {
        if self.left.iter().all(|word| word == "--") {
            return Ok(None);
        }
        self.one(what).map(Some)
    }

    /// The one word that is left, which names `what`.
    pub(super) fn one(self, what: &str) -> Result<String, String> {
        let [word] = self.names(what)?;
        Ok(word)
    }

    /// The words that are left, which are `what`. Behind `--` they may look like
    /// flags.
    pub(super) fn names<const N: usize>(mut self, what: &str) -> Result<[String; N], String> {
        if self.left.first().is_some_and(|word| word == "--") {
            self.left.remove(0);
        } else if let Some(flag) = self.left.iter().find(|word| word.starts_with('-')) {
            return Err(format!("`{flag}` is not known to `{}`", self.form));
        }
        let names: Result<[String; N], _> = self.left.try_into();
        names
            .ok()
            .filter(|names| !names.iter().any(String::is_empty))
            .ok_or_else(|| format!("`{}` needs {what}, and nothing else", self.form))
    }

    /// What is in front of `--` alone: what is behind it is no flag.
    fn flags(&self) -> usize {
        let end = self.left.iter().position(|word| word == "--");
        end.unwrap_or(self.left.len())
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
        let mut named = words(&["ask", "--to", "a", "--", "--to", "b"]);
        assert_eq!(named.needs("--to").as_deref(), Ok("a"));
        assert!(!named.is("--to"));
        let both = named.names("two words");
        assert_eq!(both, Ok(["--to".to_owned(), "b".to_owned()]));
        let ended = words(&["pipe", "--new"]).end();
        assert!(ended.is_err_and(|why| why.contains("--new")));
    }
}
