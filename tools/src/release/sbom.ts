// What is in phux. It is a program in Blood, so the list begins with its packages and those of Blood itself. It takes in
// the one that cargo-cyclonedx writes of phux-edge, which phux carries, and has what is in C and the fonts.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { Glob } from "bun";
import { Failure, required, UsageError, type Command } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { LUA, pinOf, SQLITE } from "../blood/sources.ts";

/** The package of phux itself, and that of the page of `phux web`, which it carries. */
const [PHUX, PAGE] = ["phux", "web"];

/** The font files in phux, and whose they are. */
export const FONTS = [
  {
    name: "Paper Mono",
    file: "blood/web/page/PaperMono-Regular.woff2",
    licence: "OFL-1.1",
    from: "https://github.com/paper-design/paper-mono",
  },
  {
    name: "JetBrains Mono Nerd Font",
    file: "clients/rune/assets/fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf",
    licence: "OFL-1.1",
    from: "https://github.com/ryanoasis/nerd-fonts",
  },
  {
    name: "Spleen",
    file: "blood/cli/draw/face.blood",
    licence: "BSD-2-Clause",
    from: "https://github.com/fcambus/spleen",
  },
] as const;

interface Package {
  readonly folder: string;
  readonly deps: readonly string[];
}

/** Every package in blood/ by its name. */
function packages(root: string): Map<string, Package> {
  const found = new Map<string, Package>();
  for (const path of new Glob("blood/**/package.blood").scanSync({ cwd: root })) {
    const text = readFileSync(join(root, path), "utf8");
    const name = /^ {4}name: "([^"]+)"/m.exec(text)?.[1];
    const deps = [...text.matchAll(/Dep \{\s*name: "([^"]+)"/g)].map((dep) => dep[1] ?? "");
    if (name !== undefined) found.set(name, { folder: dirname(path), deps });
  }
  return found;
}

interface Locked {
  readonly name: string;
  readonly path: string;
  readonly commit: string;
}

/** What DEPS, and what they need, are taken from: by the lock of FOLDER, or that of the workspace it is in. */
function locked(root: string, folder: string, deps: readonly string[]): Locked[] {
  const lock = [join(root, folder, "package.lock"), join(root, "blood/package.lock")].find((file) =>
    existsSync(file),
  );
  if (lock === undefined) return [];
  const entries = new Map(
    [...readFileSync(lock, "utf8").matchAll(/LockedDep \{([^}]*)\}/g)].map(([, text = ""]) => {
      const of = (field: string): string =>
        new RegExp(`^ *${field}: "([^"]+)"`, "m").exec(text)?.[1] ?? "";
      const more = /^ *deps: \[([^\]]*)\]/m.exec(text)?.[1] ?? "";
      const its = [...more.matchAll(/"([^"]+)"/g)].map((dep) => dep[1] ?? "");
      return [of("name"), { name: of("name"), path: of("path"), commit: of("commit"), its }];
    }),
  );
  const found = new Set(deps);
  // A set goes on to what is added while it is read.
  for (const name of found) for (const dep of entries.get(name)?.its ?? []) found.add(dep);
  return [...found].flatMap((name) => entries.get(name) ?? []);
}

const component = (ref: string, name: string, version: string, licence: string, from: string) => ({
  type: "library",
  "bom-ref": ref,
  name,
  ...(version && { version }),
  scope: "required",
  licenses: [{ expression: licence }],
  externalReferences: [{ type: "vcs", url: from }],
});

const BLOOD = "https://github.com/anomalyco/blood";

/** One of Blood's own packages. */
const upstream = (name: string, commit: string, path = "") => ({
  ...component(`blood+${BLOOD}#${name}`, name, commit, "MIT", BLOOD),
  purl: `pkg:github/anomalyco/blood@${commit}${path && `#${path}`}`,
});

/** What is compiled into it from C. */
function inC(): ReturnType<typeof component>[] {
  // 3540100 is 3.54.1.
  const [, major, minor, patch] = /-(\d)(\d\d)(\d\d)\d\d\.zip$/.exec(pinOf(SQLITE).url) ?? [];
  const sqlite = [major, minor, patch].map(Number).join(".");
  const lua = LUA.part?.replace("lua-", "") ?? "";
  return [
    component("c+sqlite", "SQLite", sqlite, "blessing", "https://sqlite.org/src"),
    component("c+lua", "Lua", lua, "MIT", "https://www.lua.org"),
  ];
}

/** What is in VERSION of phux, of which BOM has the crates of its edge. */
export function completed(bom: Table, version: string, root = ROOT): Table {
  const pin = table(JSON.parse(readFileSync(join(root, ".config/blood-toolchain.json"), "utf8")));
  const all = packages(root);
  const parts = new Map<string, ReturnType<typeof component>>();
  const needs = new Map<string, string[]>();
  const add = (part: ReturnType<typeof component>): string => {
    parts.set(part["bom-ref"], part);
    return part["bom-ref"];
  };
  // Its runtime and standard library are in each program, and have Unicode's tables.
  const runtime = add({
    ...upstream("blood", required(str(pin["commit"]), "the commit of Blood")),
    licenses: [{ expression: "MIT AND Unicode-3.0" }],
  });
  const ours = (name: string): string => {
    const own = all.get(name);
    if (own === undefined) throw new Failure(`blood/ has no package ${name}`);
    const ref = `phux+${own.folder}`;
    if (parts.has(ref)) return ref;
    add(component(ref, name, version, "Apache-2.0", "https://github.com/no-phux/phux"));
    const theirs = locked(root, own.folder, own.deps).map((dep) =>
      add(upstream(dep.name, dep.commit, dep.path)),
    );
    needs.set(ref, [runtime, ...theirs, ...own.deps.filter((dep) => all.has(dep)).map(ours)]);
    return ref;
  };
  const phux = ours(PHUX);
  const top = [ours(PAGE), ...inC().map(add)];
  for (const font of FONTS) {
    if (!existsSync(join(root, font.file))) throw new Failure(`${font.file} is not there`);
    top.push(
      add({
        ...component(`font+${basename(font.file)}`, font.name, "", font.licence, font.from),
        type: "file",
      }),
    );
  }
  const edge = table(table(bom["metadata"])["component"]);
  const its = str(edge["bom-ref"]);
  if (its === undefined) throw new Failure("the list of crates does not say what it is of");
  needs.set(phux, [...(needs.get(phux) ?? []), its, ...top]);
  const itself = { ...parts.get(phux), type: "application" };
  parts.delete(phux);
  return {
    ...bom,
    metadata: { ...table(bom["metadata"]), component: itself },
    components: [{ ...edge, name: "phux-edge" }, ...list(bom["components"]), ...parts.values()],
    dependencies: [
      ...[...needs].map(([ref, dependsOn]) => ({ ref, dependsOn })),
      ...list(bom["dependencies"]),
    ],
  };
}

export const sbom: Command = {
  summary: "Write what is in phux, with cargo-cyclonedx's list of the crates of phux-edge",
  usage: "CRATES VERSION OUT",
  help: "That is the packages in Blood, the edge, SQLite, Lua and the fonts. VERSION is phux's, with or without a v.",
  run([crates, version, out, ...extra]) {
    if (extra.length > 0) throw new UsageError("expected the list, a version and a file to write");
    const bom = table(JSON.parse(readFileSync(required(crates, "CRATES"), "utf8")));
    const whole = completed(bom, required(version, "VERSION").replace(/^v/, ""));
    writeFileSync(required(out, "OUT"), `${JSON.stringify(whole, null, 2)}\n`);
    status("ok", `${out}: ${list(whole["components"]).length} components`);
    return 0;
  },
};
