// Builds the client for a browser: `blood/web` as WebAssembly, and its page beside it.
import { brotliCompressSync, gzipSync } from "node:zlib";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { desk } from "./desk.ts";
import { keyOf, withImports } from "./same-rust.ts";

const PAGE = join(ROOT, "blood/web/page");
const FILES = ["index.html", "phux.css", "PaperMono-Regular.woff2", "PaperMono-OFL.txt"];
/** The icons of programs, from the font that the desktop app brings too. */
const FONTS = join(ROOT, "clients/rune/assets/fonts");
const ICONS = "JetBrainsMonoNLNerdFontMono-Regular.ttf";
const ICONS_LICENCE = "JetBrainsMono-OFL.txt";
/** All that `phux web` gives out, in one file for phux to carry. */
export const PACKED = "phux.page";
/** What the module may take on its way to a phone, in bytes after brotli. */
export const MOST = 850_000;

/** What the page is made of: the client, its manifests, Blood's packages with our patches, and what puts it together. */
export const pageSources = (): string[] => [
  "blood/client",
  "blood/web",
  "blood/phone/package.blood",
  "blood/desktop/package.blood",
  "blood/desktop/native/package.blood",
  "blood/desktop/workspace",
  "blood/desktop/patches",
  ".config/blood-toolchain.json",
  "clients/rune/assets/fonts",
  ...withImports("tools/src/blood/web-app.ts"),
];

/** What to call the page that is made of TREE, the `git ls-tree -r` of a commit. */
export function nameOfPage(tree: string): string {
  const sources = pageSources();
  const counts = (file: string): boolean =>
    sources.some((one) => file === one || file.startsWith(`${one}/`));
  const lines = tree.split("\n").filter((line) => counts(line.split("\t")[1] ?? ""));
  return `phux-page-${keyOf(lines.join("\n"), [Bun.version], /^$/)}`;
}

/** The files NAMES of DIRECTORY as one, which crates/phux-pairing/src/commands/web/page.rs takes apart. */
export function packed(directory: string, names: readonly string[]): Buffer {
  const files = names.map((name) => readFileSync(join(directory, name)));
  const head = names.map((name, at) => `${name} ${files[at]?.length ?? 0}\n`).join("");
  return Buffer.concat([Buffer.from(`${head}\n`), ...files]);
}

/**
 * The linker that comes with our Rust. It compiles the module too, and the one of Ubuntu 24.04, of
 * LLVM 20.1.2, crashes on Blood's base64. A system without our Rust links with its own.
 * It can go when https://github.com/anomalyco/blood/issues/14914 is done.
 */
function linker(): Record<string, string> {
  if (Bun.which("rustc") === null) return {};
  const rust = (what: string) => capture(["rustc", "--print", what], { cwd: ROOT }).trim();
  const found = join(rust("sysroot"), "lib/rustlib", rust("host-tuple"), "bin/gcc-ld/wasm-ld");
  return existsSync(found) ? { BLOOD_WASM_LD: found } : {};
}

/** Builds the page into OUT. */
export async function webBuild(out: string): Promise<number> {
  const to = resolve(out);
  mkdirSync(to, { recursive: true });
  const wasm = join(to, "phux.wasm");
  const code = desk(
    [
      "build",
      "web",
      "--target",
      "wasm32-unknown-unknown",
      "--emit",
      "cdylib",
      "--release",
      "--opt",
      "z",
      "-o",
      wasm,
    ],
    "web",
    linker(),
  );
  return code === 0 ? webPage(to) : code;
}

/** Puts all that belongs to the module in TO beside it, and packs the page. */
export async function webPage(to: string): Promise<number> {
  const wasm = join(to, "phux.wasm");
  const made = await Bun.build({
    entrypoints: [join(PAGE, "main.ts")],
    minify: true,
    target: "browser",
  });
  const [script] = made.outputs;
  if (script === undefined)
    throw new Failure(`the page's script: ${made.logs.map((log) => log.message).join("\n")}`);
  writeFileSync(join(to, "phux.js"), await script.text());
  for (const name of FILES) copyFileSync(join(PAGE, name), join(to, name));
  copyFileSync(join(FONTS, ICONS), join(to, "Icons.ttf"));
  copyFileSync(join(FONTS, ICONS_LICENCE), join(to, ICONS_LICENCE));
  writeFileSync(join(to, "Icons.ttf.gz"), gzipSync(readFileSync(join(FONTS, ICONS)), { level: 9 }));
  const module = readFileSync(wasm);
  // `phux web` gives this one out: a browser takes brotli only over an encrypted connection.
  writeFileSync(`${wasm}.gz`, gzipSync(module, { level: 9 }));
  writeFileSync(
    join(to, PACKED),
    packed(to, [...FILES, ICONS_LICENCE, "phux.js", "phux.wasm.gz", "Icons.ttf.gz"]),
  );
  const size = brotliCompressSync(module).length;
  if (size > MOST)
    throw new Failure(`the module takes ${size} bytes after brotli, and may take ${MOST}`);
  status("ok", `${to}: the module takes ${size} bytes after brotli`);
  return 0;
}

/** Checks the page as `tools` is checked, and tests its parts. */
export function pageCheck(): number {
  const tools = join(ROOT, "tools");
  const own = (name: string) => join(tools, "node_modules/.bin", name);
  const runs = [
    [own("oxfmt"), "-c", join(tools, ".oxfmtrc.json"), "--check", "."],
    [own("tsc"), "--noEmit", "-p", "tsconfig.json"],
    [own("oxlint"), "-c", join(tools, "oxlint.config.ts"), "--type-aware", "--deny-warnings", "."],
    ["bun", "test", "."],
  ];
  // The linter looks for its own helper on the PATH.
  const env = {
    ...process.env,
    PATH: `${join(tools, "node_modules/.bin")}:${process.env["PATH"]}`,
  };
  for (const argv of runs) {
    const ran = Bun.spawnSync(argv, { cwd: PAGE, env, stdio: ["ignore", "inherit", "inherit"] });
    if (ran.exitCode !== 0) return ran.exitCode ?? 1;
  }
  return 0;
}
