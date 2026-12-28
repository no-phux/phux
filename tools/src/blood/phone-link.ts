// Links the phone's library for the simulator with what Blood's iOS host brings, and prints the symbols that are
// still missing. Exits with 1 while there are any. Runs on a Mac, after phone.ts.
import { writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { WORK } from "./desk.ts";

const FRAMEWORKS =
  "UIKit Foundation CoreFoundation Metal QuartzCore CoreText CoreGraphics CoreVideo ImageIO IOSurface Security UniformTypeIdentifiers";

/** The symbols that Apple's linker says are undefined, once each. */
export function missing(log: string): string[] {
  const names = [...log.matchAll(/^ {2}"([^"]+)", referenced from:/gm)].map(
    (found) => found[1] ?? "",
  );
  return [...new Set(names)].toSorted();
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

function main(out: string): number {
  const clang = ["clang", "-target", "arm64-apple-ios17.4-simulator"];
  const metal = join(out, "metal.o");
  const source = join(WORK, "pkg/ui/mac/metal_mac.m");
  const drawn = xcrun(out, "metal", [
    ...clang,
    "-std=c23",
    "-fobjc-arc",
    "-c",
    source,
    "-o",
    metal,
  ]);
  console.log(
    drawn.ok ? "Blood's metal_mac.m compiles." : "Blood's metal_mac.m does not compile: metal.log.",
  );
  const linked = xcrun(out, "link", [
    ...clang,
    "-dynamiclib",
    // All of it: what nothing calls yet has to be there too.
    `-Wl,-force_load,${join(out, "libBloodPhone.a")}`,
    ...(drawn.ok ? [metal] : []),
    ...FRAMEWORKS.split(" ").flatMap((name) => ["-framework", name]),
    "-o",
    join(out, "probe.dylib"),
  ]);
  const symbols = missing(linked.log);
  writeFileSync(join(out, "missing.txt"), symbols.map((name) => `${name}\n`).join(""));
  if (linked.ok) {
    console.log("The library links.");
    return 0;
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
