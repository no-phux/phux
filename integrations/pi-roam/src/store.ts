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
		/** Changes the address alone, so an "off" at the same moment stays; `false` as for `put`. */
		rename: method(obj({ thing: AddressId, address: str() }), bool()),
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
		type Tx = Parameters<Parameters<typeof self.tx>[0]>[0];
		/** Gives `address` to `thing`'s session; `false` when it is or was another's. */
		const give = async (tx: Tx, { thing, session, address }: Pick<Row, "thing" | "session" | "address">) => {
			const owner = await tx.get(given, { address });
			if (owner !== undefined && owner.session !== session) return false;
			for await (const other of tx.rows(
				rows,
				query(Rows).where((row) => eq(row.address, address)),
			)) {
				if (other.thing !== thing) return false;
			}
			tx.put(given, { address, session });
			return true;
		};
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
					if (!(await give(tx, row))) return false;
					tx.put(rows, row);
					return true;
				}, ctx),
			rename: ({ thing, address }, ctx) =>
				self.tx(async (tx) => {
					const row = await tx.get(rows, { thing });
					if (row === undefined || !(await give(tx, { ...row, address }))) return false;
					tx.update(rows, { thing }, { address, problem: "" });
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
