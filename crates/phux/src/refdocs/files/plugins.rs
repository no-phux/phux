//! Plugin code, persistent data and observation locations, kept separate.

pub(super) const fn section() -> &'static str {
    "## Plugin packages and state\n\n\
     Installed packages live under `$XDG_DATA_HOME/phux/plugins`, falling back \
     to `~/.local/share/phux/plugins`. This data path is not profile-suffixed: \
     development tests must isolate config and data roots as well as selecting \
     a private runtime/state profile.\n\n\
     - `revisions/<encoded-plugin-id>/<content-digest>/` retains immutable code. \
       Updates publish a new address; existing processes keep their old code. \
       Linked developer packages remain explicitly mutable.\n\
     - `plugins.lock` records exact source and built-content evidence. \
       `phux plugin restore` uses retained content or verifies reconstruction; \
       it never substitutes latest for missing locked content. V1 adoption and \
       unavailable-content failures are described in [Plugins](../plugins.md).\n\
     - An interrupted package publication keeps its private recovery journal. \
       The next package writer reconciles it under the writer lock; concurrent \
       config/lock edits are refused rather than overwritten. Do not delete \
       retained code or journals to clear a diagnostic.\n\n\
     Persistent data is separate from those code trees:\n\n\
     - `$XDG_STATE_HOME/<profile-dir>/plugin-state/<encoded-plugin-id>/` is the \
       package's stable `PHUX_PLUGIN_STATE` for actions and owned panes. Identity \
       encoding preserves case and punctuation without directory-name collisions. \
       Preferences and archives survive code update, restore and disable.\n\
     - Startup sidecars retain their existing `plugin-startup/<plugin-id>/<startup-id>/` \
       state directory for compatibility. `PHUX_PLUGIN_STATE_ROOT` also names \
       the stable package root above; explicit plugin-specific overrides remain honored.\n\
     - `plugin-activation.json` in the profile state directory is bounded local \
       observation evidence, not configuration or authority. Readers verify the \
       live local server incarnation, peer, socket identity, source and freshness. \
       A saved report without a matching live observer is unknown, not healthy.\n\
     - Each `stdio-v1` invocation owns a unique private OS-temporary presentation \
       directory, exposed as hello's `invocation_path` and `PHUX_PLUGIN_INVOCATION`. \
       Only its own declared panes receive that path. It carries presentation \
       data, never authority; the owner cleans it after invocation retirement. \
       It is not a substitute for persistent plugin state.\n"
}
