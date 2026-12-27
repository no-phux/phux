//! Which build this program is.
//!
//! Packaging writes it into the finished program (`tools/src/release/build-name.ts`). Nothing compiled knows
//! the commit, so another commit with the same Rust is the same program under another name.
//! A build that nobody named is a stable one.

use std::sync::LazyLock;

const MARK: &[u8; 32] = b"phux says which build it is here";
/// For the channel, the commit and the 512 before it, a line each.
const ROOM: usize = 24 * 1024;

/// The mark, then the lines, then zeros.
static WRITTEN: [u8; MARK.len() + ROOM] = {
    let mut place = [0; MARK.len() + ROOM];
    let (mark, _) = place.split_at_mut(MARK.len());
    mark.copy_from_slice(MARK);
    place
};

struct Name {
    channel: &'static str,
    sha: &'static str,
    ancestors: &'static str,
    label: String,
}

static NAME: LazyLock<Name> = LazyLock::new(|| {
    // It changes after the build, so the compiler must not know what is in it.
    let written: &'static [u8] = std::hint::black_box(&WRITTEN);
    read(written.get(MARK.len()..).unwrap_or_default())
});

fn read(place: &'static [u8]) -> Name {
    let end = place.iter().position(|byte| *byte == 0);
    let lines = place.get(..end.unwrap_or(place.len())).unwrap_or_default();
    let lines = std::str::from_utf8(lines).unwrap_or_default();
    let (channel, rest) = lines.split_once('\n').unwrap_or_default();
    let (sha, ancestors) = rest.split_once('\n').unwrap_or_default();
    let version = env!("CARGO_PKG_VERSION");
    // phux_client_runtime::release::Build::label reads the same.
    let label = match sha.get(..7) {
        Some(short) => format!("{version}+{channel}.{short}"),
        None => version.to_owned(),
    };
    Name {
        channel,
        sha,
        ancestors,
        label,
    }
}

/// The version with the build: `1.2.3`, or `1.2.3+blood.0123456`.
#[must_use]
pub fn label() -> &'static str {
    &NAME.label
}

/// `next` or `blood`; nothing for a stable build.
#[must_use]
pub fn channel() -> Option<&'static str> {
    (!NAME.channel.is_empty()).then_some(NAME.channel)
}

/// The commit of a build that is not stable.
#[must_use]
pub fn sha() -> Option<&'static str> {
    (!NAME.sha.is_empty()).then_some(NAME.sha)
}

/// The commits before this build's, newest first, a line each.
#[must_use]
pub fn ancestors() -> &'static str {
    NAME.ancestors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_up_to_the_zeros() {
        let name = read(b"blood\n0123456789\naa\nbb\n\0\0old");
        assert_eq!((name.channel, name.sha), ("blood", "0123456789"));
        assert_eq!(name.ancestors, "aa\nbb\n");
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(name.label, format!("{version}+blood.0123456"));
    }

    #[test]
    fn a_build_without_a_name_is_stable() {
        assert_eq!(label(), env!("CARGO_PKG_VERSION"));
        assert_eq!((channel(), sha(), ancestors()), (None, None, ""));
    }
}
