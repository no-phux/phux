// Minimal's own files: the `phux` loadout, its `default_loadouts` entry,
// and the Linux phux the loadout copies into boxes.

import { existsSync, readFileSync, realpathSync, rmSync, statSync } from "node:fs";
import { isAbsolute, join, resolve } from "node:path";

import { exec, fail, phuxBin, phuxJson, saveFile, say, stateDir } from "./run.ts";
import { LOADOUT } from "./sync.ts";

const INSTALLER = "https://phux.sh/install";

/** `$XDG_CONFIG_HOME/minimal` when absolute, else `~/.config/minimal`, on every platform. */
export function minimalDir(): string {
  const xdg = process.env.XDG_CONFIG_HOME;
  return join(xdg && isAbsolute(xdg) ? xdg : join(process.env.HOME ?? "", ".config"), "minimal");
}

/**
 * The loadout: the Linux phux at `binary` lands on the box's PATH, and
 * activation starts its server so the join finds one running.
 */
export function renderLoadout(binary: string): string {
  return `# Written by phux-minimal setup, which rewrites it; remove it with phux-minimal remove.
description = "phux: this box joins your phux hub as a satellite"
patches = [
    { dest = ".local/bin/phux", source = ${JSON.stringify(binary)} },
]

[[lifecycle_hooks]]
description = "start phux so the hub can adopt this box"
on_activate = { type = "inline", value = "phux server --ensure >/dev/null 2>&1 || true" }
`;
}

const DEFAULTS = /^(\s*default_loadouts\s*=\s*\[)([^\]\n]*)(\].*)$/m;

/**
 * `config.toml` with `name` added to (`add`) or dropped from
 * `[loadouts].default_loadouts`, the rest of the file kept; `undefined`
 * when nothing changes. Throws on a shape this edit cannot make safely.
 */
export function editDefaults(text: string, name: string, add: boolean): string | undefined {
  const current: unknown = (Bun.TOML.parse(text) as any).loadouts?.default_loadouts;
  if (current !== undefined && !Array.isArray(current))
    fail("`[loadouts].default_loadouts` must be an array");
  const list = (current ?? []) as unknown[];
  if (list.includes(name) === add) return undefined;
  if (current === undefined) {
    if (/^\s*\[loadouts\]\s*$/m.test(text))
      return text.replace(/^(\s*\[loadouts\]\s*)$/m, `$1\ndefault_loadouts = ["${name}"]`);
    if (/^\s*loadouts\s*[.=]/m.test(text))
      fail("add the loadout to `[loadouts].default_loadouts` by hand");
    return `${text}${text === "" || text.endsWith("\n") ? "" : "\n"}\n[loadouts]\ndefault_loadouts = ["${name}"]\n`;
  }
  if (!DEFAULTS.test(text))
    fail(`edit \`[loadouts].default_loadouts\` by hand to ${add ? "add" : "drop"} "${name}"`);
  const next = add ? [...list, name] : list.filter((n) => n !== name);
  return text.replace(
    DEFAULTS,
    (_, head, _items, tail) => `${head}${next.map((n) => JSON.stringify(n)).join(", ")}${tail}`,
  );
}

export function installLoadout(binary: string) {
  const dir = minimalDir();
  const flat = join(dir, "loadouts", `${LOADOUT}.toml`);
  if (existsSync(flat))
    fail(
      `${flat} already defines a \`${LOADOUT}\` loadout; move it aside so this one can be written`,
    );
  const file = join(dir, "loadouts", LOADOUT, "loadout.toml");
  saveFile(file, renderLoadout(binary));
  say(`Wrote the \`${LOADOUT}\` Minimal loadout: ${file}`);
  say(`  boxes get ${binary}`);
  const config = join(dir, "config.toml");
  const edited = editDefaults(
    existsSync(config) ? readFileSync(config, "utf8") : "",
    LOADOUT,
    true,
  );
  if (edited !== undefined) {
    saveFile(config, edited);
    say(`Added \`${LOADOUT}\` to default_loadouts in ${config}`);
  }
}

export function removeLoadout() {
  const dir = minimalDir();
  const tree = join(dir, "loadouts", LOADOUT);
  const config = join(dir, "config.toml");
  let removed = existsSync(join(tree, "loadout.toml"));
  if (removed) rmSync(tree, { recursive: true });
  const edited = existsSync(config)
    ? editDefaults(readFileSync(config, "utf8"), LOADOUT, false)
    : undefined;
  if (edited !== undefined) {
    saveFile(config, edited);
    removed = true;
  }
  if (removed) say(`Removed the \`${LOADOUT}\` Minimal loadout and its default_loadouts entry`);
}

/**
 * The Linux phux boxes get: `--box-phux`, the `phux` on PATH on Linux, else
 * this hub's own version for Linux, fetched with the official installer
 * (which verifies its checksum) into a per-version cache.
 */
export function boxBinary(explicit: string | undefined): string {
  if (explicit) {
    if (!existsSync(explicit) || !statSync(explicit).isFile())
      fail(`--box-phux ${explicit} is not a file`);
    return resolve(explicit);
  }
  if (process.platform === "linux")
    return realpathSync(Bun.which(phuxBin()) ?? fail("phux is not on PATH"));
  const version = phuxJson(["version"]).client.version;
  const arch = process.arch === "arm64" ? "arm64" : "x86_64";
  const dir = join(stateDir(), `linux-${arch}-${version}`);
  const binary = join(dir, "phux");
  if (existsSync(binary)) return binary;
  // ponytail: a stable version pin; a next or source build passes --box-phux.
  say(`Downloading phux ${version} for Linux ${arch} boxes`);
  const flags = [
    "--os",
    "linux",
    "--arch",
    arch,
    "--version",
    version,
    "--install-dir",
    dir,
    "--no-modify-path",
    "--no-service",
  ];
  const r = exec(["sh", "-c", 'curl -fsSL "$0" | sh -s -- "$@"', INSTALLER, ...flags]);
  if (!r.ok || !existsSync(binary)) fail(`could not download phux ${version} for Linux: ${r.err}`);
  return binary;
}
