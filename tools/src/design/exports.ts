/** Every token export and where phux commits it. */
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { emitBloodChrome, emitBloodThemes } from "./emit/blood.ts";
import { emitColorsets } from "./emit/colorset.ts";
import { emitCss } from "./emit/css.ts";
import { emitRust } from "./emit/rust.ts";
import { paramsSha256 } from "./fit.ts";
import { validate } from "./schema.ts";
import { loadSources, type Sources } from "./sources.ts";
import { resolveTokens, type Resolved } from "./tokens.ts";
import { vectorSubset, vectors } from "./vectors.ts";

export interface Export {
  path: string;
  bytes: string;
}

/** The exports phux commits, at their repository paths; `design-gen --check` refuses drift in them. */
const COMMITTED: Record<string, string> = {
  "rust/phux_tokens.rs": "crates/phux-design/src/generated/tokens.rs",
  "derive-vectors.subset.json": "crates/phux-design/tokens/derive-vectors.subset.json",
  "blood/catalog.blood": "blood/client/screen/catalog.blood",
  "blood/chrome.blood": "blood/desktop/settings/catalog.blood",
  "css/phux-tokens.css": "crates/phux-design/tokens/css/phux-tokens.css",
  "ios/AccentColor.colorset/Contents.json":
    "clients/rune/ios/Assets/AccentColor.colorset/Contents.json",
  ...Object.fromEntries(
    ["NeedsYou", "Working", "Failed", "Done"].map((state) => [
      `ios/Status${state}.colorset/Contents.json`,
      `clients/rune/ios/Widgets/Assets/Status${state}.colorset/Contents.json`,
    ]),
  ),
};

export function tokenExports(R: Resolved, S: Sources): Export[] {
  const sha = paramsSha256(R.params);
  const model = { R, S, sha };
  const desktopThemes = R.catalog.themes.filter((t) => t.ships.includes("rune"));
  return [
    { path: "derive-vectors.subset.json", bytes: vectorSubset(vectors(R, S)) },
    { path: "rust/phux_tokens.rs", bytes: emitRust(model) },
    { path: "blood/catalog.blood", bytes: emitBloodThemes(desktopThemes) },
    {
      path: "blood/chrome.blood",
      bytes: emitBloodChrome(desktopThemes, R.catalog.aliases, R.finishes),
    },
    { path: "css/phux-tokens.css", bytes: emitCss(model) },
    ...emitColorsets(R),
  ];
}

/** Resolve the sources, refuse a failing house or schema, and return every export. */
export async function renderTokens(
  root: string,
): Promise<{ R: Resolved; S: Sources; exports: Export[] }> {
  const S = await loadSources(root);
  const R = resolveTokens(S);
  const errors = Object.values(R.verify)
    .flat()
    .filter((v) => v.severity === "error");
  if (errors.length)
    throw Error(
      `house verify failed:\n${errors.map((v) => `  ${v.id} ${(v as any).mode} ${v.role} ${v.value.toFixed(3)} < ${v.bar} on ${v.surface}`).join("\n")}`,
    );
  const problems = validate(S.schema, R.doc);
  if (problems.length)
    throw Error(
      `phux.tokens.json does not match its schema:\n  ${problems.slice(0, 20).join("\n  ")}`,
    );
  return { R, S, exports: tokenExports(R, S) };
}

/** The committed exports, keyed by repository path. */
export function committed(exports: Export[]): Export[] {
  return exports.map((e) => ({ path: COMMITTED[e.path]!, bytes: e.bytes }));
}

/** Write exports under a directory, or with check, list the ones whose bytes differ. */
export async function writeExports(
  directory: string,
  exports: Export[],
  check = false,
): Promise<string[]> {
  const stale: string[] = [];
  for (const { path, bytes } of exports) {
    const file = resolve(directory, path),
      data = Buffer.from(bytes);
    if (check) {
      let current: Buffer | undefined;
      try {
        current = await readFile(file);
      } catch {
        current = undefined;
      }
      if (!current?.equals(data)) stale.push(path);
    } else {
      await mkdir(dirname(file), { recursive: true });
      await writeFile(file, data);
    }
  }
  return stale;
}
