//! `MIRROR` (`docs/resource-kinds.md#standing-mirrors`): list a host's
//! capture targets and start or stop an on-demand mirror in a
//! `mirror-<target>` session. On macOS Rune's runner reports the targets and
//! runs the mirrors, so without it both are refused.

#[cfg(test)]
mod tests;
