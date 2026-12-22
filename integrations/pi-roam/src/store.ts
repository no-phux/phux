// One row per phux address: the session it belongs to, the address, whether it receives, and why it doesn't now.
// An address stays its session's after it is changed or removed: phux keeps mail under it, and agents know it.
// Server code of this plugin only: it checks no caller.

import {
	arr,
	bool,
	eq,
	type FacetHost,
	method,
	obj,
	type PiRoamPrincipal,
	queries,
	query,
	SessionId,
	type Static,
	str,
} from "@earendil-works/pi-roam/v1";
import { AddressId } from "./contract.ts";
import { phuxMailPlugin } from "./plugin.ts";

const COLUMNS = { thing: AddressId, session: SessionId, address: str(), on: bool(), problem: str() };

export const Row = obj(COLUMNS);
export type Row = Static<typeof Row>;

export const MailStore = phuxMailPlugin.local("store", {
	version: 1,
	params: {},
	members: {
		rows: queries(Row, { one: obj({ thing: AddressId }), receiving: obj({}) }),
		all: method(obj({}), arr(Row)),
		/** Writes `row`; `false`, writing nothing, when its address is or was another session's. */
		put: method(Row, bool()),
		/** Turns receiving on or off, for the session the thing is in now: an address moved there takes its mail along. */
		setOn: method(obj({ thing: AddressId, session: SessionId, on: bool() })),
		/** Records why no mail arrives now (`""`: it does). */
		report: method(obj({ thing: AddressId, problem: str() })),
		clear: method(obj({ thing: AddressId })),
	},
});

const Rows = phuxMailPlugin.table("addresses", { version: 1, columns: COLUMNS, key: ["thing"] });

/** Every address ever given out, and whose it is. */
const Given = phuxMailPlugin.table("given", {
	version: 1,
	columns: { address: str(), session: SessionId },
	key: ["address"],
});

export function serveStore(host: FacetHost<PiRoamPrincipal>): void {
	host.serve(MailStore, (_params, self) => {
		const rows = self.table(Rows);
		const given = self.table(Given);
		return {
			rows: self.queries(
				rows,
				{ map: (row) => row, reads: ["thing", "session", "address", "on", "problem"] },
				{
					one: ({ thing }: { thing: AddressId }) => query(Rows).where((row) => eq(row.thing, thing)),
					receiving: (_args: Record<string, never>) => query(Rows).where((row) => eq(row.on, true)),
				},
			),
			all: (_args, ctx) =>
				self.tx(async (tx) => {
					const all: Row[] = [];
					for await (const row of tx.rows(rows, query(Rows))) all.push(row);
					return all;
				}, ctx),
			put: (row, ctx) =>
				self.tx(async (tx) => {
					const owner = await tx.get(given, { address: row.address });
					if (owner !== undefined && owner.session !== row.session) return false;
					for await (const other of tx.rows(
						rows,
						query(Rows).where((r) => eq(r.address, row.address)),
					)) {
						if (other.thing !== row.thing) return false;
					}
					tx.put(rows, row);
					tx.put(given, { address: row.address, session: row.session });
					return true;
				}, ctx),
			setOn: ({ thing, session, on }, ctx) =>
				self.tx(async (tx) => {
					const row = await tx.get(rows, { thing });
					if (row === undefined) return null;
					tx.update(rows, { thing }, { session, on, problem: "" });
					tx.put(given, { address: row.address, session });
					return null;
				}, ctx),
			report: ({ thing, problem }, ctx) =>
				self.tx(async (tx) => {
					const row = await tx.get(rows, { thing });
					if (row !== undefined && row.problem !== problem) tx.update(rows, { thing }, { problem });
					return null;
				}, ctx),
			clear: ({ thing }, ctx) =>
				self.tx(async (tx) => {
					if ((await tx.get(rows, { thing })) !== undefined) tx.delete(rows, { thing });
					return null;
				}, ctx),
		};
	});
}
