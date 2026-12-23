#!/usr/bin/env node
// A stand-in for the phux CLI's mail, over a folder (`FAKE_PHUX_DIR`), for machines without phux: the same arguments
// and answers for what the plugin and its tests call. `mail.test.ts` runs on the real one too (`REAL_PHUX`).

import { randomBytes } from "node:crypto";
import {
	appendFileSync,
	existsSync,
	mkdirSync,
	readdirSync,
	readFileSync,
	renameSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { join } from "node:path";

const dir = process.env.FAKE_PHUX_DIR;
const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const print = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const fail = (words) => {
	process.stderr.write(`phux: ${words}\n`);
	process.exit(1);
};
const pane = ["PHUX_TERMINAL_ID", "PHUX_AGENT_ADDRESS", "PHUX_CHAT_RECORD"].filter((name) => name in process.env);
appendFileSync(join(dir, "calls.jsonl"), `${JSON.stringify({ args, pane })}\n`);

const mailDir = join(dir, "mail");
mkdirSync(mailDir, { recursive: true });
const all = () =>
	readdirSync(mailDir)
		.filter((name) => name.endsWith(".json"))
		.sort()
		.map((name) => ({ name, ...JSON.parse(readFileSync(join(mailDir, name), "utf8")) }));
const save = ({ name, ...mail }) => {
	const next = join(mailDir, `.${process.pid}`);
	writeFileSync(next, JSON.stringify(mail));
	renameSync(next, join(mailDir, name));
};
const shown = ({ id, thread, from, to, body }) => ({ id, thread, from, to, body });

const [group, verb] = args;
const as = option("--as");
if (group === "agent" && existsSync(join(dir, "no-server"))) {
	process.stderr.write(JSON.stringify({ error: { code: "no_server", message: "no server running" } }));
	process.exit(1);
} else if (group === "agent") {
	print({
		agents: [
			{ terminal: "@7", agent: { kind: "claude", label: "Claude" }, state: "idle", title: "Review", cwd: "/work" },
			{
				terminal: "@8",
				agent: { kind: "unknown", label: "Unknown agent" },
				state: "unknown",
				title: null,
				cwd: "/",
			},
		],
	});
} else if (verb === "send") {
	const to = args.at(-1);
	if (!/^[A-Za-z0-9._-]{1,64}$/.test(option("--thread") ?? "")) fail("--thread is required");
	if (to === "nobody") fail("no such agent");
	const operation = option("--operation-id");
	const seen = operation && all().find((mail) => mail.operation === operation);
	const body = option("-m") === "-" ? readFileSync(0, "utf8") : option("-m");
	const mail = seen ?? {
		id: randomBytes(16).toString("hex"),
		thread: option("--thread"),
		from: as,
		to: [to],
		body,
		operation,
	};
	if (!seen) save({ name: `${String(Date.now()).padStart(15, "0")}-${mail.id}.json`, ...mail });
	print({ mail: shown(mail) });
} else if (verb === "read") {
	print({
		mail: all()
			.filter((mail) => mail.to.includes(as))
			.map(shown),
	});
} else if (verb === "settle") {
	const receipt = args.at(-1);
	const mail = all().find((one) => one.receipt === receipt);
	if (existsSync(join(dir, "fail-settle"))) {
		rmSync(join(dir, "fail-settle"));
		fail("the keeper went away");
	}
	if (mail) save({ ...mail, receipt: undefined, taken: !args.includes("--release") });
	print({});
} else if (verb === "wait") {
	const until = Date.now() + Number(option("--timeout")) * 1000;
	const look = () => {
		const mail = all().find((one) => one.to.includes(as) && !one.taken && !(one.receipt && one.leased > Date.now()));
		if (mail === undefined && Date.now() < until) return setTimeout(look, 50);
		if (mail === undefined) print({ mail: [], text: null });
		else {
			const receipt = randomBytes(16).toString("hex");
			save({ ...mail, receipt, leased: Date.now() + 500 });
			print({ mail: [shown(mail)], receipt });
		}
		process.exit(0);
	};
	process.stdin.resume().on("end", () => process.exit(0));
	look();
} else fail(`unexpected: ${args.join(" ")}`);
