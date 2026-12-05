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
path is used exactly as supplied, not its parent. Direct scripts in managed
revisions resolve defaults with `phux plugin state-path MANIFEST --default-for-script`
(`PHUX_BIN` selects the CLI). Rust determines ownership through canonical paths,
including symlinked stores; unmanaged checkouts still default to `<plugin>/state`.
Implicit defaults require that resolver; failure never falls back into code.
Explicit state/archive overrides bypass resolution.

Managed updates and bundled refreshes copy legacy `state/` into the persistent
plugin state directory without overwriting existing files. Identical files are
safe to retry; initial differing files stop the update and name both paths.
Successful migration records durable, source-content-addressed receipts under
`.phux-legacy-migrations/` in persistent state, so stale retained files are not
replayed after the external archive evolves. Originals and unknown package-local
data stay at their original absolute paths.

Existing checkout users: [preserve old plugin state](../README.md#moving-from-examplesplugins)
before using the relocated package.
