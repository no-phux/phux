// The address kind on the server: who may connect a session, the address itself, and sending as it.

import {
	type Caller,
	type Ctx,
	callerKeyOf,
	defineFacet,
	forbidden,
	invalid,
	type PiRoamPrincipal,
	sessionOf,
	until,
	Workspace,
	type WorkspaceId,
} from "@earendil-works/pi-roam/v1";
import { callerOf, OwnerAccess, thingServer } from "@earendil-works/pi-roam/v1/server";
import { SessionWorkspace } from "@earendil-works/pi-roam/v1/sessions";
import { ADDRESS_PREFIX, AddressKind, type Agent } from "./contract.ts";
import { serveDelivery } from "./delivery.ts";
import { messages } from "./messages.ts";
import { agents, send } from "./phux.ts";
import { MailStore, serveStore } from "./store.ts";

export default defineFacet((host) => {
	serveStore(host);
	serveDelivery(host);
	thingServer(host, AddressKind, {
		implement: ({ thing, workspace, caller, self }) => {
			const store = self.get(MailStore, {});
			const row = self.liveQuery(store.rows.one, { thing }, { first: 1 });
			const now = () => {
				const found = row.value.rows[0];
				if (found === undefined) throw forbidden("phux mail: this address is gone");
				return found;
			};
			/** The address, for its own session's agent alone: an agent let in from elsewhere may not speak as it. */
			const mine = () => {
				const found = now();
				if (caller.kind !== "agent" || caller.session !== found.session || !found.on)
					throw forbidden("phux mail: only the agent of the session this address is on for may use it");
				return found;
			};
			return {
				mailbox: () =>
					self.derive([row], ([{ rows }]) => {
						const { address, on, problem } = rows[0] ?? {
							address: `${ADDRESS_PREFIX}none`,
							on: false,
							problem: "",
						};
						return { address, on, problem };
					}),
				setOn: async ({ on }, ctx) => {
					// Anyone with Edit may disconnect the session; connecting it is the owner's.
					if (on) {
						await checkOwner(caller, ctx);
						await sessionName(workspace, ctx);
					}
					return store.setOn({ thing, session: on ? sessionOf(workspace) : now().session, on }, ctx);
				},
				rename: async ({ address }, ctx) => {
					await checkOwner(caller, ctx);
					if (!(await store.rename({ thing, address }, ctx))) throw taken(address);
					return null;
				},
				send: async ({ mail, call }, ctx) => {
					const { address } = mine();
					// A linked host names this one `hub`.
					if (mail.to.replace(/^hub\//, "") === address)
						throw invalid("args", "phux mail: that is this session's own address");
					return { id: await send(address, mail, `${sessionOf(workspace)}:${thing}:${call}`, ctx.abortSignal) };
				},
				agents: async (_args, ctx) => {
					const { address } = mine();
					const others = (await store.all({}, ctx)).filter((other) => other.on && other.address !== address);
					const sessions = others.map(
						(other): Agent => ({
							to: other.address,
							agent: "Pi Roam",
							state: "unknown",
							about: "a Pi session",
						}),
					);
					return [...(await agents(ctx.abortSignal)), ...sessions];
				},
			};
		},
		making: async ({ thing, workspace, input, by }, ctx) => {
			await checkOwner(callerOf(by), ctx);
			const name = await sessionName(workspace, ctx);
			const store = await ctx.get(MailStore, {});
			const row = { thing, session: sessionOf(workspace), on: true, problem: "" };
			if (input.address !== undefined) {
				if (!(await store.put({ ...row, address: input.address }, ctx))) throw taken(input.address);
				return;
			}
			const base = addressFrom(name);
			for (let n = 1; ; n++) {
				if (await store.put({ ...row, address: n === 1 ? base : `${base}-${n}` }, ctx)) return;
			}
		},
		deleted: async (thing, ctx) => {
			await (await ctx.get(MailStore, {})).clear({ thing }, ctx);
		},
	});
});

/** The address for a session named `name`: `Fix the login!` is `roam-fix-the-login`. */
export function addressFrom(name: string): string {
	const slug = name
		.normalize("NFKD")
		.replace(/\p{M}+/gu, "")
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, "-")
		.slice(0, 40)
		.replace(/^-+|-+$/g, "");
	return `${ADDRESS_PREFIX}${slug === "" ? "session" : slug}`;
}

/** Refuses anyone but the Pi's owner: mail reaches the agents running as them. */
async function checkOwner(caller: Caller, ctx: Ctx<PiRoamPrincipal>): Promise<void> {
	if (caller.kind === "person") {
		const access = await ctx.get(OwnerAccess, { callerKey: callerKeyOf(caller) });
		if (access.owner.value) return;
	}
	throw forbidden("phux mail: only the Pi's owner connects a session to phux", {
		message: messages.message("ownerOnly"),
	});
}

/** The name of session `workspace`; refused for a place of any other kind, whose sessions would share one address. */
async function sessionName(workspace: WorkspaceId, ctx: Ctx<PiRoamPrincipal>): Promise<string> {
	const place = await ctx.get(Workspace, { workspace });
	try {
		const info = await until(place.info, () => true, ctx);
		if (info.kind === SessionWorkspace.name) return info.name;
	} finally {
		place.release();
	}
	throw invalid("args", "phux mail: an address belongs to one session", {
		message: messages.message("sessionOnly"),
	});
}

const taken = (address: string) =>
	invalid("args", `phux mail: ${address} is taken`, { message: messages.message("taken", address) });
