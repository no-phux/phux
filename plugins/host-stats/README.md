# host-stats

Samples this host's resource usage once a minute and publishes the latest
sample and a day of history as the `phux.host-stats/v1` Global metadata key,
so every client (Rune, the phone, a script) can chart each host it reaches.

- `sampler` is a startup sidecar: the server starts it, keeps it running,
  and stops it with the server. It runs the `host-stats-worker` built into
  `phux` with `--run`.
- `show` prints a fresh sample beside the saved history, without publishing,
  from the palette or through `phux config run com.phux.host-stats show`.

Each sample costs one `sysctl` and one `ps` on macOS, and two `/proc` reads
and one `ps` on Linux. Samples go into a ring of seven days at one a minute
(10,080 samples), one file per server socket in the plugin's state
directory (the sidecar's `PHUX_PLUGIN_STATE_ROOT`, which hooks and actions
see as `PHUX_PLUGIN_STATE`), replaced atomically after every sample, so
history survives server restarts and upgrades.

## Turning it on

The plugin ships with phux. To start sampling, add this to `config.toml`:

```toml
[builtin-plugins]
host-stats = true
```

Or run `phux plugin enable host-stats`; `phux plugin disable host-stats`
stops the sidecar. The saved history stays on disk.

## Contract

Key `phux.host-stats/v1`, Global scope, written by the host's owner and
readable by every client allowed `observe@global`. The value is compact
JSON, at most 16 KiB, rewritten every minute:

```json
{"v":1,"host":"mini","latest":{"t":1766200000000,"load":[1.04,1.51,1.68],"cores":18,"mem_free_pct":87.0,"swap_used_mb":5016,"disk_free_gb":412.3,"agents":3,"top":[{"name":"OrbStack Helper","mb":4532},{"name":"claude","mb":818},{"name":"phux","mb":808}]},"series":{"start_ms":1766113600000,"step_s":720,"load1":[null,1.2,2.4],"mem_free_pct":[null,86.0,80.0],"swap_used_mb":[null,5016,5020],"disk_free_gb":[null,412.4,412.3],"agents":[null,2,3]}}
```

(`series` arrays are shortened here; each has exactly 120 entries.)

| Field | Meaning |
| --- | --- |
| `v` | Always `1`. Fields are only ever added; ignore unknown ones. |
| `host` | This machine's short host name. |
| `latest` | The newest sample. A value the platform could not read is absent. |
| `latest.t` | When it was taken (Unix ms). |
| `latest.load` | The 1, 5 and 15 minute load averages. |
| `latest.cores` | Logical CPUs; divide `load` by it for load per core. |
| `latest.mem_free_pct` | Memory free, 0 to 100: macOS `kern.memorystatus_level` (what `memory_pressure` prints as free percentage), Linux `MemAvailable / MemTotal`. |
| `latest.swap_used_mb` | Swap in use, MB. |
| `latest.disk_free_gb` | Free space for ordinary users on the data volume (`/System/Volumes/Data` on macOS, `/` on Linux), GB (10^9 bytes). |
| `latest.agents` | Panes on this server, not its satellites, that carry an agent record. |
| `latest.top` | Up to 3 processes by resident memory, largest first: `name` (at most 48 characters) and `mb`. |
| `series.start_ms` | The start of the day the series cover: `latest.t` minus 24 hours. |
| `series.step_s` | Seconds per point (720). Point `i` covers `start_ms + i * step_s` up to the next point. |
| `series.<metric>` | 120 points for `load1`, `mem_free_pct`, `swap_used_mb`, `disk_free_gb`, and `agents`. Each is the largest sample in its interval for `load1`, `swap_used_mb`, and `agents`, the smallest for `mem_free_pct` and `disk_free_gb`, so spikes and dips survive; `null` when no sample landed there (the host was off, or the plugin was). |
