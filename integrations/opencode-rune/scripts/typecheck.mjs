#!/usr/bin/env node
// Type-checks the plugin against the host contract of an OpenCode (Rune) checkout:
//
//   RUNE_PLUGINS=/path/to/opencode-rune/plugins node scripts/typecheck.mjs
//
// The contract's declarations are generated files of that repository and are not copied here,
// so this check is run by hand when the plugin or the contract changes. It needs `tsc` on PATH.

import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const types = process.env.RUNE_PLUGINS ? resolve(process.env.RUNE_PLUGINS) : "";
if (!types || !existsSync(join(types, "opencode.d.ts"))) {
    console.error("typecheck: set RUNE_PLUGINS to the plugins/ folder of an OpenCode (Rune) checkout");
    process.exit(2);
}

const work = mkdtempSync(join(tmpdir(), "phux-rune-types-"));
const config = join(work, "tsconfig.json");
writeFileSync(
    config,
    JSON.stringify({
        compilerOptions: {
            target: "ES2022",
            module: "Preserve",
            moduleResolution: "Bundler",
            allowJs: true,
            checkJs: true,
            noEmit: true,
            strict: false,
            lib: ["ES2022"],
            types: [],
            paths: { "@opencode/*": [join(types, "types", "*")] },
        },
        include: [
            join(types, "opencode.d.ts"),
            join(types, "types", "**", "*.d.ts"),
            join(root, "types.d.ts"),
            join(root, "plugin", "*.js"),
        ],
    })
);
const tsc = spawnSync(process.env.TSC || "tsc", ["--noEmit", "-p", config], { stdio: "inherit" });
rmSync(work, { recursive: true, force: true });
if (tsc.error) {
    console.error(`typecheck: could not run tsc: ${tsc.error.message}`);
    process.exit(2);
}
process.exit(tsc.status ?? 1);
