// Links the phone's library for the simulator and prints the symbols that neither it, iOS nor the app's own view gives.
// Exits with 1 while there are any. Runs on a Mac, after phone.ts.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { ROOT } from "../lib/repo.ts";

const TRIPLE = "arm64-apple-ios26.0-simulator";
const FRAMEWORKS =
  "UIKit Foundation CoreFoundation Metal QuartzCore CoreText CoreGraphics CoreVideo ImageIO IOSurface Security UniformTypeIdentifiers";

/** The symbols that Apple's linker says are undefined, once each. */
export function missing(log: string): string[] {
  const names = [...log.matchAll(/^ {2}"([^"]+)", referenced from:/gm)].map(
    (found) => found[1] ?? "",
  );
  return [...new Set(names)].toSorted();
}

/** The symbols that Swift gives in TEXT, as the linker spells them. */
export function given(text: string): Set<string> {
  const names = [...text.matchAll(/@_cdecl\("(\w+)"\)/g)].map((found) => `_${found[1] ?? ""}`);
  return new Set(names);
}

function view(): string {
  const sources = join(ROOT, "clients/rune/ios/Sources");
  const files = [...new Bun.Glob("*.swift").scanSync({ cwd: sources })];
  return files.map((name) => readFileSync(join(sources, name), "utf8")).join("\n");
}

/** Symbols by who has to give them: the first word of a name, as in `phux_native`. */
export function byOwner(symbols: readonly string[]): Map<string, string[]> {
  const owners = new Map<string, string[]>();
  for (const symbol of symbols) {
    const name = symbol.replace(/^_/, "");
    const owner = /^(phux_native|phux|ui|blood)_/.exec(name)?.[1] ?? "other";
    owners.set(owner, [...(owners.get(owner) ?? []), name]);
  }
  return owners;
}

function xcrun(out: string, name: string, argv: readonly string[]): { ok: boolean; log: string } {
  const ran = Bun.spawnSync(["xcrun", "--sdk", "iphonesimulator", ...argv]);
  const log = ran.stdout.toString() + ran.stderr.toString();
  writeFileSync(join(out, `${name}.log`), log);
  return { ok: ran.exitCode === 0, log };
}

/** Whether Swift can read the headers through a bridging header, as the app build does. */
function readable(out: string): boolean {
  const renderer = existsSync(join(out, "ui"));
  const header = join(out, "bridge.h");
  const swift = join(out, "bridge.swift");
  const includes = ["BloodPhone.h", ...(renderer ? ["ui/mac/ui_abi.h"] : [])];
  writeFileSync(header, includes.map((name) => `#include "${name}"\n`).join(""));
  writeFileSync(swift, renderer ? "let create = ui_metal_create\n" : "");
  const flags = ["-target", TRIPLE, "-I", out, "-import-objc-header", header];
  const read = xcrun(out, "swift", ["swiftc", ...flags, "-typecheck", swift]);
  console.log(read.ok ? "Swift reads the headers." : `Swift fails to:\n\n${read.log.slice(-4000)}`);
  return read.ok;
}

function main(out: string): number {
  const read = readable(out);
  const linked = xcrun(out, "link", [
    "clang",
    "-target",
    TRIPLE,
    "-dynamiclib",
    // All of it: what nothing calls yet has to be there too.
    `-Wl,-force_load,${join(out, "libBloodPhone.a")}`,
    ...FRAMEWORKS.split(" ").flatMap((name) => ["-framework", name]),
    "-o",
    join(out, "probe.dylib"),
  ]);
  const undefinedHere = missing(linked.log);
  const app = given(view());
  const symbols = undefinedHere.filter((name) => !app.has(name));
  writeFileSync(join(out, "missing.txt"), symbols.map((name) => `${name}\n`).join(""));
  if (linked.ok || (undefinedHere.length > 0 && symbols.length === 0)) {
    console.log(`Nothing is missing. The app's view gives ${undefinedHere.length} symbols.`);
    return read ? 0 : 1;
  }
  // Something else than a symbol: say what, rather than "0 missing".
  if (symbols.length === 0) console.log(`The link failed:\n\n${linked.log.slice(-4000)}`);
  for (const [owner, names] of byOwner(symbols))
    console.log(
      `\n### ${owner}: ${names.length} missing\n\n${names.map((name) => `- \`${name}\``).join("\n")}`,
    );
  return 1;
}

if (import.meta.main) {
  const [out] = Bun.argv.slice(2);
  if (!out || !isAbsolute(out)) {
    console.error("usage: bun tools/src/blood/phone-link.ts ABS_OUT_DIR");
    process.exit(2);
  }
  process.exit(main(out));
}
