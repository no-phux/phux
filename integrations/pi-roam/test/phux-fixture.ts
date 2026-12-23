// The phux a test runs: the stand-in, or the real one named by `REAL_PHUX` on a mail store of its own.

import { execFile } from "node:child_process";
import { cp, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const REAL = process.env.REAL_PHUX;
export const IS_REAL = REAL !== undefined;

export type Mail = { readonly from: string; readonly thread: string; readonly body: string };
export type Phux = {
	/** Sends as an agent in phux. */
	readonly send: (from: string, to: string, body: string, thread?: string) => Promise<void>;
	/** Every message `address` was sent. */
	readonly inbox: (address: string) => Promise<Mail[]>;
	/** The stand-in's calls so far: arguments, and the variables naming a pane each saw. */
	readonly calls: () => Promise<{ readonly args: string[]; readonly pane: string[] }[]>;
	/** Makes the stand-in's next settle fail. */
	readonly failSettle: () => Promise<void>;
	/** Makes the stand-in answer as phux does without its server. */
	readonly stopServer: () => Promise<void>;
	readonly close: () => Promise<void>;
};

/** Points the plugin at a fresh phux, as a Pi started inside phux pane 3053 would run it. */
export async function phux(): Promise<Phux> {
	const dir = await mkdtemp(join(tmpdir(), "phux-mail-"));
	const bin = REAL ?? fileURLToPath(new URL("fake-phux.mjs", import.meta.url));
	const before = { ...process.env };
	// State, sockets and config of its own: the plugin and the test's agents share one mail store, apart from this user's.
	const own = { FAKE_PHUX_DIR: dir, XDG_STATE_HOME: dir, XDG_RUNTIME_DIR: dir, XDG_CONFIG_HOME: dir };
	Object.assign(process.env, own, { PHUX_BIN: bin, PHUX_TERMINAL_ID: "3053" });
	const env = { ...own, HOME: dir, PATH: process.env.PATH };
	const run = async (...args: string[]) =>
		JSON.parse((await promisify(execFile)(bin, args, { env, encoding: "utf8" })).stdout);
	return {
		send: async (from, to, body, thread = "tests") => {
			await run("mail", "send", "--as", from, "--thread", thread, "-m", body, "--json", "--", to);
		},
		inbox: async (address) => (await run("mail", "read", "--as", address, "--all", "--peek", "--json")).mail,
		calls: async () =>
			(await readFile(join(dir, "calls.jsonl"), "utf8"))
				.trim()
				.split("\n")
				.map((line) => JSON.parse(line)),
		failSettle: () => writeFile(join(dir, "fail-settle"), ""),
		stopServer: () => writeFile(join(dir, "no-server"), ""),
		close: async () => {
			// The real phux starts a keeper for the store: this test's own, by the pid it wrote.
			const keeper = await readFile(join(dir, "phux/work/keeper.pid"), "utf8").catch(() => undefined);
			if (keeper !== undefined) process.kill(Number.parseInt(keeper, 10));
			for (const name of [...Object.keys(own), "PHUX_BIN", "PHUX_TERMINAL_ID"]) {
				if (before[name] === undefined) delete process.env[name];
				else process.env[name] = before[name];
			}
			await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
		},
	};
}

/**
 * A folder with only the files the package ships, as a Pi installs it. The package's own folder won't load in a test:
 * its `node_modules` holds the tested Pi Roam, whose plugins would lie inside this one.
 */
export async function shipped(): Promise<{ readonly dir: string; readonly remove: () => Promise<void> }> {
	const parent = await mkdtemp(join(tmpdir(), "phux-mail-plugin-"));
	const dir = join(parent, "pi-roam");
	const from = fileURLToPath(new URL("../", import.meta.url));
	for (const name of ["package.json", "plugin.json", "README.md", "src"])
		await cp(join(from, name), join(dir, name), { recursive: true });
	return { dir, remove: () => rm(parent, { recursive: true, force: true }) };
}
