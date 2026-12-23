// Mail between phux and chosen Pi sessions, on Pi Roam's real server with a scripted model: only a session its owner
// connected is reachable, each message is placed once, and an address belongs to one session.

import assert from "node:assert/strict";
import { after, afterEach, before, beforeEach, describe, it } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import {
	type Ctx,
	BACKGROUND_CONTEXT as context,
	idOf,
	type PiRoamPrincipal,
	type SessionId,
	sessionOf,
	Workspace,
	type WorkspaceId,
	withTicks,
} from "@earendil-works/pi-roam/v1";
import { makeWorkspace, Things } from "@earendil-works/pi-roam/v1/server";
import { SessionControl, SessionWorkspace } from "@earendil-works/pi-roam/v1/sessions";
import {
	ids,
	owner as machineOwner,
	type PagePerson,
	person,
	TEST_MODEL_PROVIDER,
	type TestServer,
	testModelProvider,
	testServer,
} from "@earendil-works/pi-roam/v1/testing";
import { type AddressId, AddressKind, type Mailbox } from "../src/contract.ts";
import { IS_REAL, type Phux, phux, shipped } from "./phux-fixture.ts";

let plugin: Awaited<ReturnType<typeof shipped>>;
before(async () => {
	plugin = await shipped();
});
after(() => plugin.remove());

let p: Phux;
let t: TestServer;
let owner: PagePerson;
let pi: WorkspaceId;
let model: { provider: Awaited<ReturnType<typeof testModelProvider>>; model: never; thinking: "off" };

beforeEach(async () => {
	p = await phux();
	t = await testServer({ plugins: [plugin.dir, TEST_MODEL_PROVIDER] }, context);
	owner = await machineOwner(t, context);
	pi = await asServer(async (ctx) => (await ctx.get(Things, {})).pi({}, ctx));
	const provider = await testModelProvider(t, { workspace: pi, by: owner, script: ["Read it."] }, context);
	model = { provider, model: ids.model("faux-1") as never, thinking: "off" };
});
afterEach(async () => {
	try {
		await t?.close(context);
	} finally {
		await p?.close();
	}
});

const asServer = <T>(fn: (ctx: Ctx<PiRoamPrincipal>) => Promise<T>) => t.host.root(fn, context);
const as = async <T>(who: PagePerson, fn: (ctx: Ctx<PiRoamPrincipal>) => Promise<T>) =>
	(await t.client(who, context)).root(fn, context);

const session = (name: string) =>
	asServer(async (ctx) => {
		const by = { kind: "person", person: owner.person } as const;
		const things = await ctx.get(Things, {});
		const made = await makeWorkspace(things, SessionWorkspace, { workspace: pi, name, input: { model }, by }, ctx);
		return sessionOf(made.workspace);
	});

/** `who` adds a phux address at `workspace`, as the page's "+ New" does. */
const connect = (who: PagePerson, workspace: WorkspaceId, address?: string) =>
	as(who, async (ctx) => {
		const place = withTicks(await ctx.get(Workspace, { workspace }), "make");
		assert.ok(place !== undefined, "may make here");
		const input = address === undefined ? {} : { address };
		const made = await place.makeThing({ kind: AddressKind.name, name: "phux address", input }, ctx);
		return idOf(AddressKind, { kind: AddressKind.name, thing: made.thing }) as AddressId;
	});

const editing = <T>(
	workspace: WorkspaceId,
	thing: AddressId,
	fn: (edit: NonNullable<ReturnType<typeof edited>>, ctx: Ctx<PiRoamPrincipal>) => Promise<T>,
) =>
	as(owner, async (ctx) => {
		const edit = edited(await ctx.get(AddressKind.contract, { workspace, thing }));
		assert.ok(edit !== undefined, "may edit");
		return fn(edit, ctx);
	});
const edited = (ref: Awaited<ReturnType<Ctx<PiRoamPrincipal>["get"]>> & object) =>
	withTicks(ref as never, "edit" as never) as
		| {
				readonly mailbox: { readonly value: Mailbox };
				setOn(args: { on: boolean }, ctx: Ctx<PiRoamPrincipal>): Promise<unknown>;
				rename(args: { address: string }, ctx: Ctx<PiRoamPrincipal>): Promise<unknown>;
		  }
		| undefined;

/** Who wrote each input the session's agent answered, oldest first. */
const answered = (of: SessionId) =>
	asServer(async (ctx) => {
		const { answers } = await (await ctx.get(SessionControl, { session: of })).answer({ entries: 100 }, ctx);
		return answers.map(({ author }) => (author === null ? "" : author.kind === "subagent" ? "" : author.name));
	});

async function eventually<T>(read: () => Promise<T>, want: (value: T) => boolean): Promise<T> {
	const end = Date.now() + 20_000;
	for (;;) {
		const value = await read();
		if (want(value)) return value;
		if (Date.now() > end) assert.fail(`still ${JSON.stringify(value)}`);
		await delay(50);
	}
}

describe("a connected session", () => {
	it("gets a message as a new input, once, and another session gets nothing", async () => {
		const [chosen, other] = [await session("Blocks lead"), await session("Private notes")];
		await connect(owner, chosen);
		await p.send("@7", "roam-blocks-lead", "Is the core landed?");
		await p.send("@7", "roam-private-notes", "Anyone there?");
		assert.deepEqual(
			await eventually(
				() => answered(chosen),
				({ length }) => length > 0,
			),
			["@7 (phux)"],
		);
		await delay(1_000);
		assert.deepEqual(await answered(chosen), ["@7 (phux)"]);
		assert.deepEqual(await answered(other), []);
	});

	it("places a message once when phux goes away before it is settled", { skip: IS_REAL }, async () => {
		const chosen = await session("Blocks lead");
		await p.failSettle();
		await connect(owner, chosen);
		await p.send("@7", "roam-blocks-lead", "one");
		await p.send("@7", "roam-blocks-lead", "two");
		await eventually(
			() => answered(chosen),
			({ length }) => length >= 2,
		);
		const settled = async () => (await p.calls()).filter(({ args }) => args[1] === "settle").length;
		await eventually(settled, (count) => count >= 3);
		assert.equal((await answered(chosen)).length, 2);
	});

	it("takes nothing while off, and the waiting mail once on again", async () => {
		const chosen = await session("Blocks lead");
		const thing = await connect(owner, chosen);
		await editing(chosen, thing, (edit, ctx) => edit.setOn({ on: false }, ctx));
		await p.send("@7", "roam-blocks-lead", "later");
		await delay(1_000);
		assert.deepEqual(await answered(chosen), []);
		await editing(chosen, thing, (edit, ctx) => edit.setOn({ on: true }, ctx));
		await eventually(
			() => answered(chosen),
			({ length }) => length === 1,
		);
	});

	it("lets its session's worker stop once it has answered", async () => {
		const chosen = await session("Blocks lead");
		await connect(owner, chosen);
		await p.send("@7", "roam-blocks-lead", "one");
		await eventually(
			() => answered(chosen),
			({ length }) => length === 1,
		);
		const worker = async (): Promise<string> => (await t.workers(context))[chosen]?.status ?? "stopped";
		await eventually(worker, (status) => status === "stopped");
		await p.send("@7", "roam-blocks-lead", "two");
		await eventually(
			() => answered(chosen),
			({ length }) => length === 2,
		);
	});

	it("stays off when it is renamed at the same moment", async () => {
		const chosen = await session("Blocks lead");
		const thing = await connect(owner, chosen);
		for (let n = 0; n < 20; n++) {
			await editing(chosen, thing, async (edit, ctx) => {
				await edit.setOn({ on: true }, ctx);
				await delay(60);
				await Promise.all([edit.setOn({ on: false }, ctx), edit.rename({ address: `roam-n${n}` }, ctx)]);
				// The page's copy follows a moment after the writes.
				await delay(60);
				const { on, address } = edit.mailbox.value;
				assert.deepEqual({ on, address }, { on: false, address: `roam-n${n}` });
			});
		}
	});

	it("never runs phux as the pane the Pi was started in", { skip: IS_REAL }, async () => {
		await connect(owner, await session("Blocks lead"));
		const calls = await eventually(
			() => p.calls().catch(() => []),
			({ length }) => length > 0,
		);
		assert.deepEqual(
			calls.flatMap(({ pane }) => pane),
			[],
		);
	});
});

describe("who may connect one", () => {
	it("refuses another person, even an Admin of the session", async () => {
		const chosen = await session("Blocks lead");
		const ann = await person(t, { name: "Ann", in: [chosen], role: "admin" }, context);
		await assert.rejects(connect(ann, chosen), /only the Pi's owner/);
	});

	it("refuses a place above sessions, a name outside roam-, and an address in use", async () => {
		const [one, two] = [await session("Same"), await session("Same")];
		await assert.rejects(connect(owner, pi), /one session/);
		await assert.rejects(connect(owner, one, "phall"));
		const first = await connect(owner, one);
		const second = await connect(owner, two);
		const address = (at: SessionId, thing: AddressId) =>
			editing(at, thing, async (edit) => edit.mailbox.value.address);
		assert.deepEqual([await address(one, first), await address(two, second)], ["roam-same", "roam-same-2"]);
		await assert.rejects(
			editing(two, second, (edit, ctx) => edit.rename({ address: "roam-same" }, ctx)),
			/taken/,
		);
	});

	it("keeps an address for its session after it is changed or removed", async () => {
		const [one, two] = [await session("Same"), await session("Other")];
		const thing = await connect(owner, one);
		await editing(one, thing, (edit, ctx) => edit.rename({ address: "roam-new" }, ctx));
		await assert.rejects(connect(owner, two, "roam-same"), /taken/);
		await editing(one, thing, (edit, ctx) => edit.rename({ address: "roam-same" }, ctx));
		await asServer(async (ctx) => (await ctx.get(Things, {})).remove({ thing }, ctx));
		await assert.rejects(connect(owner, two, "roam-same"), /taken/);
		await p.send("@7", "roam-same", "for the first session");
		await connect(owner, two);
		await connect(owner, one);
		await eventually(
			() => answered(one),
			({ length }) => length === 1,
		);
		assert.deepEqual(await answered(two), []);
	});
});
