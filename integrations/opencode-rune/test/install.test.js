// scripts/install.sh, run against a throwaway data folder: it copies every file of plugin/, and
// --remove takes the folder out again.

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync, mkdirSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");

const root = join(__dirname, "..");

/**
 * @param {string} data
 * @param {string[]} args
 */
function install(data, args) {
    return spawnSync("sh", [join(root, "scripts", "install.sh"), ...args], {
        env: { PATH: process.env.PATH || "/usr/bin:/bin", HOME: data, RUNE_DATA_DIR: data },
        encoding: "utf8",
    });
}

test("install copies exactly the plugin's files, fresh, and --remove takes them out", () => {
    const data = mkdtempSync(join(tmpdir(), "phux-rune-install-"));
    try {
        const target = join(data, "plugins", "phux");
        mkdirSync(target, { recursive: true });
        writeFileSync(join(target, "stale.js"), "");
        const first = install(data, []);
        assert.equal(first.status, 0, first.stderr);
        assert.deepEqual(readdirSync(target).sort(), readdirSync(join(root, "plugin")).sort());
        const removed = install(data, ["--remove"]);
        assert.equal(removed.status, 0, removed.stderr);
        assert.equal(existsSync(target), false);
    } finally {
        rmSync(data, { recursive: true, force: true });
    }
});
