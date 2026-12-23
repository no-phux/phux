---
group: automate
order: 6.5
nav: Configuration results
---

# Configuration results

Use `phux config` with `--json` to trace a setting to its source and check effective limits.

For other commands, see [JSON results](./json-results.md).

## Configuration inputs and provenance

See [types and enums](./spec/config.schema.json) and [annotated defaults](./reference/config.md).
Validate before reloading:

```sh
phux config check candidate.toml
phux config show --layers --json | jq '.keys[] | select(.key == "sidebar.width")'
```

The second command inspects the active files: `config_path` names the config,
`layers[]` contains `index`, `kind` and `path`, and `keys[]` maps each `key`
to its one-based `layer` and optional `element_layers` for arrays.

`phux config check --json` has three outcomes:

| Exit | Result |
|---|---|
| 0 | Report on stdout, `ok: true`. A missing default file uses shipped defaults and sets `exists: false`. |
| 1 | Report on stdout, `ok: false`. Inspect `findings[]` for errors. |
| 2 | `invalid_config` error on stderr for malformed TOML, an unreadable file or a missing explicit path. |

The report includes `schema_version: 1`, `config`, `exists`, `ok`,
`truncated` and `findings[]` (`path`, `fault`, `severity`, `message`,
`origin`). If `truncated` is true, fix the listed problems and run it again.

These integer bounds are inclusive. `config check` checks them even when
the JSON schema only specifies an unsigned type.

| TOML key | Default | Accepted range |
|---|---:|---:|
| `defaults.history-bytes` | 10485760 | 0–67108864 |
| `defaults.agent-log-bytes` | 4194304 | 0–67108864 |
| `defaults.event-journal-bytes` | 1048576 | 0–67108864 |
| `defaults.event-journal-entries` | 4096 | 0–1048576 |
| `defaults.approval-max-pending` | 64 | 0–1024 |
| `defaults.approval-max-pending-total` | 1024 | 0–65536 |
| `defaults.approval-ttl-secs` | 120 | 1–86400 |
| `defaults.retain-on-exit-max` | 256 | 0–4096 |
| `limits.metadata-value-bytes` | 262144 | 4096–4294967295 |
| `restore.scrollback` | 0 | 0–10000 |

See also [bindings](./reference/keys.md), [desktop shortcuts](./reference/app-keys.md)
and [environment variables](./reference/environment.md).

### Effective limits

The values below can parse successfully and still change at runtime.
`defaults.retain-on-exit-max-secs` (86400) caps both the default
`retain-on-exit-secs` (600) and explicit retention requests.
`sidebar.hosts-refresh-secs` defaults to 10 and has a floor of 2.
`sidebar.agents-share` (50) accepts 0–255. Zero hides the panel.
When the sidebar has content and at least two rows left after plugins
and the footer, a positive percentage gives each panel at least one row.

The desktop app clamps these `[rune]` values on load.
Defaults assume no saved preference. A file value wins at startup.

| Key | Default | Effective range |
| --- | --- | --- |
| `font-size` | 13 | 8–32 points |
| `interface-size` | 100 | 80–200% |
| `glass` | 0 | 0–100% |
| `sidebar-width` | Auto (208–264) | 160–480 points when set |
| `quick-terminal-size` | 0.4 | 0.2–0.9 of display height |
| `line-height` | 1.3 | 1–2 times text size |
| `cell-width` | 0 | −0.2–0.5 times text size added per cell |
| `font-weight` | 400 | 100–900 |
| `minimum-contrast` | 1 (off) | 1–21 |
| `cursor-thickness` | 2 pixels | 0.5–4 points when set |
| `cursor-blink` | `"program"` | 100–2000 ms per phase for integers |

Blink speeds: `"fast"` 350 ms, `"normal"` and `"program"` 600 ms,
`"slow"` 900 ms, `"off"` disables blinking.

### Configuration reports

These reports use `schema_version: 1` except `config agents`, which uses 2.

| Command with `--json` | Fields |
| --- | --- |
| `config path` | `path`, `exists`. |
| `config show` | Requires `--layers`. See [configuration inputs and provenance](#configuration-inputs-and-provenance) for `config_path`, `layers[]` and `keys[]`. |
| `config init` | `command`, `ok`, `lines[]`. |
| `config reload` | `command`, `ok`, `lines[]`, `applied` (`true` on confirmation, `false` when `not_applied[]` names mirrors or producers that don't run as configured, `null` for older servers), `changed` (the top-level sections that differ from the config the server last applied, sorted; `[]` when none; `null` for older servers). Server refusal keeps the running config, writes the reason to stderr (plain text, not JSON) and exits 1. |
| `config keys` | `prefix` (`keys`, `source`), `bindings[]` (`table`, `keys`, `action`, `args`, `source`), `skipped[]` (`binding`, `error`). |
| `config agents` | `live`, `agents[]` (see below). |
| `config plugins` | `plugins[]` with `id`, `name`, `version`, `min_phux_version`, `description`, `manifest_path`, `plugin_root`, `enabled`, `platforms`, `build`, `agents`, `actions`, `events`, `panes`, `links`, `profiles`. |
| `config distro list` | `distros[]`, `search_dirs[]`. |
| `config distro current`, `config distro use`, `config distro off` | `config`, `distro`, `reload_required`, `message`. |
| `config settings` | `config`, `settings[]`: `key`, `section`, `title`, `kind` (`bool`, `integer`, `text`, `choice`, `command`, `chord` or `color`), `optional`, nullable `choices[]`, `min`, `max`, `summary`, `detail`, `applies` (`reload`, `next-attach` or `next-start`), nullable `value`, `default`, `origin` (`user`, `extends` or `default`), nullable `layer`. Values are text that `config set` accepts. |
| `config set`, `config unset` | `config`, `setting` (its row after the edit), nullable `previous` (your file's value before), nullable `line`, `message`. |
| `config labs list` | `config`, `developer_mode`, `labs[]` (`id`, `title`, `detail`, `scope`, `value`, `default`, `state`), `unknown`. |
| `config labs developer`, `config labs set` | `key`, `value`, `message`. |
| `config import-tmux` | `toml`, `entries`, `notes`, `saved`, `applied`. |
| `config run` | `plugin_id`, `action_id`, `command` (argument array), `cwd`, `outcome`, nullable `exit_code`, `stdout`, `stderr`, `duration_ms`. |

`live: false` means no live feed was available, including an unreachable
server. Each `config agents` row has `plugin_id`, `plugin_enabled`, `id`,
`label`, `description`, `contexts`, `state`, `attention`, `source`,
`declared` and `runtime`. `declared` preserves the manifest's `state` and
`attention`.
When `source` is `runtime`, the live values take precedence. The matching
record includes `terminal`, `name`, `state`, `attention`, `asked` and
optional `kind` and `session`. Otherwise `source` is `manifest` and
`runtime` is null.

For `config run`, check `outcome` even on exit 125. `timed_out` exits 125;
`completed` returns the action's exit code if it fits in 0–255, otherwise 1.
