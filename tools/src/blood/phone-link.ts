// Compiles the iPhone app's view for the phone's library, links the two for the simulator, and prints what Swift
// refuses and the symbols still missing. Exits with 1 while there is any of that. Runs on a Mac, after phone.ts.
import { existsSync, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { ROOT } from "../lib/repo.ts";

const TRIPLE = "arm64-apple-ios26.0-simulator";
const SOURCES = join(ROOT, "clients/rune/ios/Sources");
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

/** Compiles the app's view for the library, with the flags of `cargo xtask ios build`, into an object to link. */
function host(out: string): string[] {
  if (!existsSync(join(out, "ui"))) return [];
  const sources = [...new Bun.Glob("Hand*.swift").scanSync({ cwd: SOURCES })].toSorted();
  if (sources.length === 0) return [];
  const header = join(out, "bridge.h");
  const includes = [join(SOURCES, "../Bridge.h"), "ui/mac/ui_abi.h"];
  writeFileSync(header, includes.map((name) => `#include "${name}"\n`).join(""));
  const object = join(out, "host.o");
  const strict = ["-swift-version", "6", "-strict-concurrency=complete", "-warnings-as-errors"];
  const seen = ["-target", TRIPLE, "-I", out, "-import-objc-header", header];
  const made = ["-module-name", "Host", "-wmo", "-parse-as-library", "-emit-object", "-o", object];
  const files = sources.map((name) => join(SOURCES, name));
  const built = xcrun(out, "swift", ["swiftc", ...strict, ...seen, ...made, ...files]);
  if (built.ok) {
    console.log(`Swift compiles ${sources.join(", ")}.`);
    return [object];
  }
  const errors = built.log.split("\n").filter((line) => /^\S.*: (error|warning): /.test(line));
  const said = errors.length > 0 ? [...new Set(errors)].join("\n") : built.log.slice(-4000);
  console.log(`Swift does not compile the view:\n\n${said.replaceAll(`${SOURCES}/`, "")}\n`);
  return [];
}

function main(out: string): number {
  const view = host(out);
  const swift = view.length > 0;
  const linked = xcrun(out, "link", [
    // Swift knows where its own libraries are.
    ...(swift ? ["swiftc", "-emit-library", ...view] : ["clang", "-dynamiclib"]),
    "-target",
    TRIPLE,
    // All of it: what nothing calls yet has to be there too.
    ...["-force_load", join(out, "libBloodPhone.a")].flatMap((flag) => ["-Xlinker", flag]),
    ...FRAMEWORKS.split(" ").flatMap((name) => ["-framework", name]),
    "-o",
    join(out, "probe.dylib"),
  ]);
  const symbols = missing(linked.log);
  writeFileSync(join(out, "missing.txt"), symbols.map((name) => `${name}\n`).join(""));
  if (linked.ok) {
    console.log("The library links.");
    return swift || !existsSync(join(out, "ui")) ? 0 : 1;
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
