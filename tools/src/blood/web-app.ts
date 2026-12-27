// Builds the client for a browser: `blood/web` as WebAssembly, and its page beside it.
import { brotliCompressSync } from "node:zlib";
import { copyFileSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { sh } from "../dev/shell.ts";
import { desk } from "./desk.ts";

const PAGE = join(ROOT, "blood/web/page");
const FILES = ["index.html", "phux.css", "PaperMono-Regular.woff2", "PaperMono-OFL.txt"];
/** What Blood writes and every browser of the last years reads. */
const FEATURES =
  "simd bulk-memory sign-ext nontrapping-float-to-int mutable-globals multivalue reference-types"
    .split(" ")
    .map((name) => `--enable-${name}`);
/** What the module may take on its way to a phone, in bytes after brotli. */
export const MOST = 800_000;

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
  );
  if (code !== 0) return code;
  smaller(wasm);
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
  const size = brotliCompressSync(readFileSync(wasm)).length;
  if (size > MOST)
    throw new Failure(`the module takes ${size} bytes after brotli, and may take ${MOST}`);
  status("ok", `${out}: the module takes ${size} bytes after brotli`);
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

/** Without binaryen (`nix develop` has it) the module works and is larger. */
function smaller(wasm: string): void {
  if (Bun.which("wasm-opt") === null) return;
  const ran = sh(["wasm-opt", ...FEATURES, "-Oz", wasm, "-o", `${wasm}.new`], { cwd: ROOT });
  if (ran.code !== 0) {
    rmSync(`${wasm}.new`, { force: true });
    throw new Failure(`wasm-opt: ${ran.stderr}`);
  }
  renameSync(`${wasm}.new`, wasm);
}
