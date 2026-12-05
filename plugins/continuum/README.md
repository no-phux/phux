# Continuum

Saves workspace archives through server event hooks and restores them via
the CLI. It does not run inside the phux server or preserve running processes.

```sh
export XDG_CONFIG_HOME="$PWD/plugins/continuum/config"

cargo run -q -p phux --bin phux -- config plugins --json
phux --socket "$SOCKET" archive export --output "$ARCHIVE"
phux --socket "$SOCKET" archive import "$ARCHIVE"
```

The `autosave` hook writes `phux archive export` output to a profile archive.
The default profile is
`default`; override it with `CONTINUUM_WORKSPACE_PROFILE`. By default archives live
under `PHUX_PLUGIN_STATE`, outside the package revision; override with
`CONTINUUM_DIR` or `CONTINUUM_ARCHIVE`. A runtime-provided sidecar state
path is used exactly as supplied, not its parent. Direct script use without
`PHUX_PLUGIN_STATE` retains the legacy `<plugin>/state` fallback.

Managed updates and bundled refreshes copy legacy `state/` into the persistent
plugin state directory without overwriting existing files. Identical files are
safe to retry; differing files stop the update and name both paths. Originals
and unknown package-local data stay in the retained previous tree.

Existing checkout users: [preserve old plugin state](../README.md#moving-from-examplesplugins)
before using the relocated package.
