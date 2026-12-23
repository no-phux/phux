// The phux CLI as this plugin uses it: send, wait, settle, and list agents. Only the Pi's server runs it.
//
// A Pi started from a phux pane inherits the variables naming that pane, so its programs would speak as the pane. Every
// call here drops those and names its own address (`--as`). The ones that choose which phux to reach stay.

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { type Agent, DEFAULT_THREAD, type Outgoing } from "./contract.ts";

/** One message taken for an address, held for it until `settle` or a minute has passed. */
export type Delivery = {
	readonly id: string;
	readonly from: string;
	readonly thread: string;
	readonly body: string;
	readonly receipt: string;
};

/** How long one wait lasts without mail, in seconds. */
const WAIT_SECONDS = 300;

/** How long any other call may take. */
const CALL_MS = 20_000;

/** The most output a call may print. */
const OUTPUT_MAX = 8 * 1024 * 1024;

/** Where phux is when a Pi started outside a shell doesn't have it on `PATH`. */
const USUAL_PLACES = [join(homedir(), ".local/bin/phux"), "/opt/homebrew/bin/phux", "/usr/local/bin/phux"];

/** Sends `mail` as `address`; a repeat with the same `key` sends nothing and answers the first message's id. */
export async function send(address: string, mail: Outgoing, key: string, signal?: AbortSignal): Promise<string> {
	const operation = createHash("sha256").update(key).digest("hex").slice(0, 32);
	const args = ["mail", "send", "--as", address, "--operation-id", operation];
	const words = ["--thread", mail.thread ?? DEFAULT_THREAD, "-m", "-", "--json", "--", mail.to];
	const answer = await call([...args, ...words], { input: mail.message, signal });
	return text(record(answer.mail), "id");
}

/** The next message for `address`, or `undefined` when none came in time. An abort takes nothing. */
export async function wait(address: string, signal: AbortSignal): Promise<Delivery | undefined> {
	const args = ["mail", "wait", "--as", address, "--lease", "--limit", "1", "--until-stdin-closes", "--json"];
	const answer = await call([...args, "--timeout", String(WAIT_SECONDS)], {
		signal,
		timeoutMs: WAIT_SECONDS * 1000 + CALL_MS,
	});
	if (!Array.isArray(answer.mail)) throw unreadable();
	if (answer.mail.length === 0) return undefined;
	const mail = record(answer.mail[0]);
	return {
		id: text(mail, "id"),
		from: text(mail, "from"),
		thread: text(mail, "thread"),
		body: text(mail, "body"),
		receipt: text(answer, "receipt"),
	};
}

/** Ends a delivery: it reached the session, or it goes back to the inbox. */
export async function settle(address: string, receipt: string, arrived: boolean): Promise<void> {
	await call(["mail", "settle", "--as", address, "--json", ...(arrived ? [] : ["--release"]), "--", receipt], {});
}

/** The agents phux lists: those in this server's panes and in the hosts linked to it. */
export async function agents(signal?: AbortSignal): Promise<Agent[]> {
	const { code, out, err } = await run(["agent", "list", "--json"], { signal });
	// Mail works without phux's server; only its panes need one.
	if (code !== 0 && errorOf(err)?.code === "no_server") return [];
	const answer = answerOf(["agent", "list"], code, out, err);
	if (!Array.isArray(answer.agents)) throw unreadable();
	return answer.agents.map(record).flatMap((row) => {
		const agent = record(row.agent);
		if (agent.kind === "unknown") return [];
		const about = [row.title, row.cwd].filter((part) => typeof part === "string" && part !== "").join(" in ");
		return [{ to: text(row, "terminal"), agent: text(agent, "label"), state: text(row, "state"), about }];
	});
}

type Options = { readonly input?: string; readonly signal?: AbortSignal | undefined; readonly timeoutMs?: number };

/** Runs `phux` with `args` and answers its JSON; throws with what it said when it fails. */
async function call(args: readonly string[], options: Options): Promise<Record<string, unknown>> {
	const { code, out, err } = await run(args, options);
	return answerOf(args, code, out, err);
}

function answerOf(args: readonly string[], code: number | null, out: string, err: string): Record<string, unknown> {
	if (code !== 0) throw new Error(failure(err) || `phux ${args[0]} ${args[1]} exited with ${code}`);
	try {
		return record(JSON.parse(out));
	} catch {
		throw unreadable();
	}
}

/** What phux said went wrong: the message of its JSON error, or its words as they are. */
export function failure(err: string): string {
	const message = errorOf(err)?.message;
	return (typeof message === "string" ? message : err.trim()).slice(0, 500);
}

/** The error of a failed `--json` call; `undefined` for plain words. */
function errorOf(err: string): Record<string, unknown> | undefined {
	try {
		return record(record(JSON.parse(err)).error);
	} catch {
		return undefined;
	}
}

function run(args: readonly string[], { input, signal, timeoutMs = CALL_MS }: Options) {
	const deadline = AbortSignal.timeout(timeoutMs);
	return new Promise<{ code: number | null; out: string; err: string }>((resolve, reject) => {
		const child = spawn(executable(), args, {
			env: environment(),
			signal: signal === undefined ? deadline : AbortSignal.any([signal, deadline]),
			stdio: ["pipe", "pipe", "pipe"],
		});
		const out: Buffer[] = [];
		const err: Buffer[] = [];
		let size = 0;
		const keep = (into: Buffer[]) => (chunk: Buffer) => {
			size += chunk.length;
			if (size > OUTPUT_MAX) child.kill();
			else into.push(chunk);
		};
		child.stdout.on("data", keep(out));
		child.stderr.on("data", keep(err));
		child.once("error", (error) => reject("code" in error && error.code === "ENOENT" ? notInstalled() : error));
		child.once("close", (code) =>
			resolve({ code, out: Buffer.concat(out).toString(), err: Buffer.concat(err).toString() }),
		);
		// A program that ended early closes its stdin; its exit says why.
		child.stdin.on("error", () => {});
		// Left open without input: a wait ends when this process does.
		if (input !== undefined) child.stdin.end(input);
	});
}

function executable(): string {
	const named = process.env.PHUX_BIN;
	if (named !== undefined && named !== "") return named;
	const onPath = (process.env.PATH ?? "")
		.split(":")
		.some((folder) => folder !== "" && existsSync(join(folder, "phux")));
	return onPath ? "phux" : (USUAL_PLACES.find((place) => existsSync(place)) ?? "phux");
}

/** What says who a program speaks as in phux. */
const IDENTITY = ["PHUX_TERMINAL_ID", "PHUX_AGENT_ADDRESS", "PHUX_CHAT_RECORD"];

/** This process's environment without its identity in phux (see the file's head). */
function environment(): NodeJS.ProcessEnv {
	return Object.fromEntries(Object.entries(process.env).filter(([name]) => !IDENTITY.includes(name)));
}

function record(value: unknown): Record<string, unknown> {
	if (value === null || typeof value !== "object" || Array.isArray(value)) throw unreadable();
	return value as Record<string, unknown>;
}

function text(from: Record<string, unknown>, field: string): string {
	const value = from[field];
	if (typeof value !== "string") throw unreadable();
	return value;
}

const unreadable = () => new Error("phux gave an answer this plugin can't read; update phux or the plugin");
const notInstalled = () => new Error("phux isn't installed where Pi can find it");
