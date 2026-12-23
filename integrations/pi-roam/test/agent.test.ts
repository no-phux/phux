// The session's agent and phux, through a real worker with a scripted model: it has the tools only while its session is
// connected, lists phux's agents without the plain shells, and sends as its session's address.

import assert from "node:assert/strict";
import { after, afterEach, before, beforeEach, it } from "node:test";
import { BACKGROUND_CONTEXT as context } from "@earendil-works/pi-roam/v1";
import { makeThing, Things } from "@earendil-works/pi-roam/v1/server";
import {
	owner as machineOwner,
	TEST_MODEL_PROVIDER,
	type TestHarness,
	type TestServer,
	testHarness,
	testServer,
} from "@earendil-works/pi-roam/v1/testing";
import { fauxAssistantMessage, fauxText, fauxToolCall } from "@earendil-works/pi-roam/v1/worker";
import { AddressKind } from "../src/contract.ts";
import { IS_REAL, type Phux, phux, shipped } from "./phux-fixture.ts";

let plugin: Awaited<ReturnType<typeof shipped>>;
before(async () => {
	plugin = await shipped();
});
after(() => plugin.remove());

let p: Phux;
let t: TestServer;
let h: TestHarness;
beforeEach(async () => {
	p = await phux();
	t = await testServer({ plugins: [plugin.dir, TEST_MODEL_PROVIDER] }, context);
	h = await testHarness(t, { plugins: [plugin.dir] }, context);
});
afterEach(async () => {
	try {
		await h?.close(context);
	} finally {
		await t?.close(context);
		await p?.close();
	}
});

/** Connects the agent's session as the owner, and waits until its worker holds the address. */
async function connect() {
	const owner = await machineOwner(t, context);
	const { thing } = await t.host.root(
		async (ctx) =>
			makeThing(
				await ctx.get(Things, {}),
				AddressKind,
				{
					workspace: h.workspace,
					name: "phux address",
					input: { address: "roam-lead" },
					by: { kind: "person", person: owner.person },
				},
				ctx,
			),
		context,
	);
	await h.held(thing, ({ granted }) => granted.has("use"), context);
}

/** Runs `code` as the agent's script; what it answered. */
async function script(code: string) {
	h.respond([
		fauxAssistantMessage([fauxToolCall("codemode", { code })], { stopReason: "toolUse" }),
		fauxAssistantMessage([fauxText("Done.")]),
	]);
	assert.equal((await h.ask("Go.", context)).status, "done");
	return h.results().at(-1)!;
}

it("sends as its session's address, not as the pane the Pi was started in", async () => {
	await connect();
	const sent = await script(
		'return await tools.phux__mail__address__send({ to: "@7", thread: "blocks", message: "Landed." });',
	);
	assert.equal(sent.isError, false, sent.text);
	const [mail] = await p.inbox("@7");
	assert.deepEqual([mail?.from, mail?.thread, mail?.body], ["roam-lead", "blocks", "Landed."]);
});

it("sends without a thread, and one message for each call", async () => {
	await connect();
	const call = 'tools.phux__mail__address__send({ to: "@7", message: "Hi." })';
	const sent = await script(`await ${call}; return await ${call};`);
	assert.equal(sent.isError, false, sent.text);
	assert.deepEqual(
		(await p.inbox("@7")).map(({ thread }) => thread),
		["roam", "roam"],
	);
});

it("says why a message was refused", async () => {
	await connect();
	for (const to of ["roam-lead", "hub/roam-lead"]) {
		const own = await script(`return await tools.phux__mail__address__send({ to: "${to}", message: "Hi" });`);
		assert.match(own.text, /own address/);
	}
});

it("lists phux's agents, not its shells", { skip: IS_REAL }, async () => {
	await connect();
	const listed = await script("return await tools.phux__mail__address__agents({});");
	assert.match(listed.text, /"to":\s*"@7"/);
	assert.doesNotMatch(listed.text, /@8/);
});

it("lists nobody, without failing, while phux's server is down", { skip: IS_REAL }, async () => {
	await p.stopServer();
	await connect();
	const listed = await script("return await tools.phux__mail__address__agents({});");
	assert.equal(listed.isError, false, listed.text);
	assert.doesNotMatch(listed.text, /"to"/);
});

it("has no phux tools while its session isn't connected", async () => {
	const answer = await script("return typeof tools.phux__mail__address__send;");
	assert.doesNotMatch(answer.text, /function/);
	assert.doesNotMatch([...h.sections().values()].join("\n"), /phux__mail/);
});
