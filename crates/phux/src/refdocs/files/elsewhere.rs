//! The sections after the state directory: the macOS server bundle, and
//! paths that were decided against.

pub(super) const fn sections() -> &'static str {
    "## Server bundle (macOS)\n\n\
     The install script and `phux update` keep the signed server app \
     under `~/Library/Application Support/sh.phux/Server`: \
     `Versions/<release>/phux Server.app` and `Versions/Current`, a \
     symlink to the release in use. `<release>` is `vX.Y.Z`, or \
     `<channel>.<commit>` on the next and blood channels. The previous release is kept for \
     `phux update --rollback`; older ones are removed. Servers start \
     through `Versions/Current` when it holds the same build as the \
     CLI, so macOS privacy grants survive updates \
     ([macOS permissions](../install.md#macos-permissions)). It is not \
     profile-scoped: a development build never runs it.\n\n\
     ## Decided: not built\n\n\
     A `server.pid` file and a `journal/` directory of per-pane PTY \
     output for crash recovery are decided: not built. \
     Neither path exists today; a crash loses every pane's \
     scrollback. The `EVENT` stream is a separate, memory-bounded \
     journal that carries no PTY bytes. Workspace \
     archives are written only where `phux archive export` or \
     `phux server --autosave` is pointed.\n"
}
