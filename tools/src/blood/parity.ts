// What the Rust terminal UI does, read from its sources, against the ranked
// list in blood/parity/items.toml and the probes that passed on a client.
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { Failure } from "../lib/command.ts";
import { repoPath, ROOT } from "../lib/repo.ts";
import { list, str, strings, table } from "../lib/value.ts";
import type { Probe } from "./probe.ts";
import type { Results } from "./run.ts";

const LIST = "blood/parity/items.toml";
const RANKS = ["daily", "weekly", "seldom"] as const;
type Rank = (typeof RANKS)[number];

/** What passes between a terminal and a program; no source lists it. */
const INPUT = ["keys", "paste", "mouse", "resize", "signals", "pictures"];

/** Config sections a terminal client reads. */
const CLIENT = ["keybindings", "status", "sidebar", "chrome", "notifications", "theme", "host"];
CLIENT.push("sessions", "icons", "plugins", "update", "lua");
/** Sections and keys the server, another client or a `phux` verb reads. A new one is in neither. */
const ELSEWHERE = ["defaults", "hooks.<event>", "builtin-plugins", "satellites", "connector"];
ELSEWHERE.push("uplink", "share", "mirrors", "producers", "remote", "projects", "experimental");
ELSEWHERE.push("developer", "labs", "policy", "audit", "voice", "iroh", "organize", "restore");
ELSEWHERE.push("forward", "rune", "limits");
/** The `[defaults]` keys crates/phux-tui/src/settings.rs and the attach read. */
const DEFAULTS = ["clipboard-read", "clipboard-write", "lock-size", "mouse"];

const read = (path: string): string => readFileSync(repoPath(path), "utf8");

function matches(text: string, pattern: RegExp): string[] {
  return [...text.matchAll(pattern)].map((match) => match[1] ?? "");
}

function config(): string[] {
  const page = read("docs/reference/config.md");
  const found: string[] = [];
  for (const section of matches(page, /^\| `(\[+[^\]]+\]+)`/gm)) {
    const name = section.replace(/[[\]]/g, "");
    if (CLIENT.includes(name)) found.push(section);
    else if (!ELSEWHERE.includes(name)) {
      throw new Failure(`config section ${section} is new: say in parity.ts who reads it`);
    }
  }
  for (const key of matches(page, /^\| `([a-z-]+\.[a-z-]+)` \|/gm)) {
    const [section = "", name = ""] = key.split(".");
    if (CLIENT.includes(section) || (section === "defaults" && DEFAULTS.includes(name))) {
      found.push(key);
    }
  }
  return found;
}

function overlays(): string[] {
  const found: string[] = [];
  for (const path of new Glob("crates/phux-tui/src/**/*.rs").scanSync({ cwd: ROOT })) {
    if (path.endsWith("tests.rs")) continue;
    const shipped = read(path).replace(/#\[cfg\(test\)\]\nimpl RenderOverlay for/g, "");
    found.push(...matches(shipped, /^impl RenderOverlay for (\w+)/gm));
  }
  return found;
}

function frames(): string[] {
  const schema = table(JSON.parse(read("docs/spec/wire-schema.json")));
  const known = new Set(list(schema["frames"]).map((frame) => str(table(frame)["name"])));
  const handler = read("crates/phux-tui/src/attach/server_frame/handler.rs");
  const names = matches(handler, /FrameKind::(\w+)/g).map((name) =>
    name.replace(/(?<=[a-z])(?=[A-Z])/g, "_").toUpperCase(),
  );
  const strange = names.filter((name) => !known.has(name));
  if (strange.length > 0) throw new Failure(`not in the wire schema: ${strange.join(", ")}`);
  return names;
}

/** Everything the sources say there is, as `kind:name`. */
export function sources(): Set<string> {
  const kinds: Record<string, string[]> = {
    input: INPUT,
    frame: frames(),
    action: matches(read("docs/reference/actions.md"), /^\| `([a-z-]+)` \|/gm),
    overlay: overlays(),
    widget: matches(read("docs/reference/widgets.md"), /^## `([a-z-]+)`/gm),
    config: config(),
  };
  const all = Object.entries(kinds).flatMap(([kind, names]) => {
    if (names.length === 0) throw new Failure(`found no ${kind} in the sources`);
    return names.map((name) => `${kind}:${name}`);
  });
  return new Set(all);
}

export interface Items {
  readonly ranked: ReadonlyMap<string, Rank>;
  readonly unwanted: ReadonlyMap<string, string>;
  /** Why a ranked item has no probe. It still counts as missing. */
  readonly unprobed: ReadonlyMap<string, string>;
}

export function parseItems(text: string): Items {
  const document = table(Bun.TOML.parse(text));
  const ranked = new Map<string, Rank>();
  const unwanted = new Map<string, string>();
  const once = (item: string): void => {
    if (ranked.has(item) || unwanted.has(item))
      throw new Failure(`${LIST}: ${item} is there twice`);
  };
  for (const rank of RANKS) {
    for (const [kind, names] of Object.entries(table(document[rank]))) {
      for (const name of strings(names)) {
        once(`${kind}:${name}`);
        ranked.set(`${kind}:${name}`, rank);
      }
    }
  }
  for (const [item, reason] of Object.entries(table(document["unwanted"]))) {
    once(item);
    unwanted.set(item, str(reason) ?? "");
  }
  const unprobed = new Map(
    Object.entries(table(document["unprobed"])).map(([item, reason]) => [item, str(reason) ?? ""]),
  );
  return { ranked, unwanted, unprobed };
}

/** What the list and the sources disagree about, and probes for items that do not exist. */
export function disagreements(
  items: Items,
  found: ReadonlySet<string>,
  probes: Readonly<Record<string, Probe>>,
): string[] {
  const listed = new Set([...items.ranked.keys(), ...items.unwanted.keys()]);
  return [
    ...[...found].filter((item) => !listed.has(item)).map((item) => `${LIST} lacks ${item}`),
    ...[...listed].filter((item) => !found.has(item)).map((item) => `${item} is in no source`),
    ...Object.entries(probes).flatMap(([name, { covers }]) =>
      covers.filter((item) => !listed.has(item)).map((item) => `probe ${name} covers ${item}`),
    ),
    ...[...items.unprobed.keys()]
      .filter((item) => !items.ranked.has(item))
      .map((item) => `${item} is unprobed but not ranked`),
    ...Object.entries(probes).flatMap(([name, { covers }]) =>
      covers
        .filter((item) => items.unprobed.has(item))
        .map((item) => `${item} is unprobed, yet probe ${name} covers it`),
    ),
  ];
}

export function checkedItems(probes: Readonly<Record<string, Probe>>): Items {
  const items = parseItems(read(LIST));
  const wrong = disagreements(items, sources(), probes);
  if (wrong.length > 0) throw new Failure(wrong.join("\n"));
  return items;
}

/** Markdown: how much of each rank works, then what is missing and which probe says so. */
export function report(
  items: Items,
  probes: Readonly<Record<string, Probe>>,
  results: Results,
): string {
  const lines = ["| Needed | Works | Missing | Of those, unprobed |", "|---|---|---|---|"];
  const missing: string[] = [];
  for (const rank of RANKS) {
    const works: string[] = [];
    const broken: string[] = [];
    const unprobed: string[] = [];
    for (const [item, its] of items.ranked) {
      if (its !== rank) continue;
      const covering = Object.keys(probes).filter((name) => probes[name]?.covers.includes(item));
      const failed = covering.filter((name) => results[name] !== null);
      if (covering.length === 0) unprobed.push(item);
      else if (failed.length === 0) works.push(item);
      else broken.push(`\`${item}\` (${failed.join(", ")})`);
    }
    const lacking = broken.length + unprobed.length;
    lines.push(`| ${rank} | ${works.length} | ${lacking} | ${unprobed.length} |`);
    if (broken.length > 0) missing.push(`**${rank}, failing a probe:** ${broken.join(", ")}.`);
    if (unprobed.length > 0) {
      const names = unprobed.map((item) => `\`${item}\``).join(", ");
      missing.push(`**${rank}, no probe yet:** ${names}.`);
      for (const item of unprobed) {
        const reason = items.unprobed.get(item);
        if (reason !== undefined) missing.push(`\`${item}\` has none because ${reason}.`);
      }
    }
  }
  return [...lines, "", ...missing.flatMap((line) => [line, ""])].join("\n").trimEnd();
}
