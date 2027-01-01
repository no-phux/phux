// Bundle separate entries. Only the share page can dial a WebSocket.
import { appendFileSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { webBuild } from "../../../tools/src/blood/web-app.ts";
import { installWorkspace } from "./native/build.ts";

const kit = Bun.argv[2];
if (!kit || !isAbsolute(kit) || Bun.argv.length !== 3)
  throw new Error("usage: bun clients/rune/android/install.ts ABS_KIT_DIR");

const here = (file: string) => join(import.meta.dir, file);
const assets = join(kit, "assets/phone");
if ((await webBuild(assets)) !== 0) throw new Error("Could not build the Blood session client");
for (const file of ["phux.page", "phux.wasm.gz", "Icons.ttf.gz"]) rmSync(join(assets, file));
// The browser entry reads location.href. On Android the host supplies the
// address once, in memory, so WebView never navigates to a credential.
const built = await Bun.build({
  entrypoints: [here("phone.ts"), here("../../../blood/web/page/main.ts")],
  target: "browser",
  minify: true,
  define: { "location.href": "globalThis.phuxInvite" },
  naming: "[name].[ext]",
});
if (!built.success) throw new AggregateError(built.logs, "Could not bundle the share screen");
for (const file of built.outputs)
  await Bun.write(join(assets, file.path.endsWith("/main.js") ? "phux.js" : "phone.js"), file);
const index = join(assets, "index.html");
const html = readFileSync(index, "utf8");
if (!html.includes('src="phux.js"')) throw new Error("Missing session entry point");
writeFileSync(index, html.replace('src="phux.js"', 'src="phone.js"'));
appendFileSync(join(assets, "phux.css"), readFileSync(here("phone.css")));
const paired = await Bun.build({
  entrypoints: [here("../../../blood/web/page/main.ts")],
  target: "browser",
  minify: true,
  plugins: [{
    name: "paired-way",
    setup(build) {
      build.onResolve({ filter: /\/(address|refused)\.ts$/ }, () => ({ path: here("paired.ts") }));
      build.onLoad({ filter: /\/web\/page\/link\.ts$/ }, ({ path }) => ({
        loader: "ts",
        contents: `import { Socket as WebSocket } from ${JSON.stringify(here("paired.ts"))};\n` +
          readFileSync(path, "utf8"),
      }));
    },
  }],
});
if (!paired.success) throw new AggregateError(paired.logs, "Could not bundle paired sessions");
await Bun.write(join(assets, "paired.js"), paired.outputs[0]!);
const local = html
  .replace('src="phux.js"', 'src="paired.js"')
  .replace(/connect-src [^;]+;/, "connect-src 'self';");
if (!local.includes("connect-src 'self';") || /wss?:/.test(local))
  throw new Error("The paired page must only connect to local assets");
writeFileSync(join(assets, "paired.html"), local);
installWorkspace(kit);
