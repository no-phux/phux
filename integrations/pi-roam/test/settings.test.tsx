// The address's settings on page stand-ins: a reader sees it, an editor turns it off and renames it, and a problem shows.

import assert from "node:assert/strict";
import { afterEach, it } from "node:test";
import { BACKGROUND_CONTEXT as context } from "@earendil-works/pi-roam/v1";
import { ids } from "@earendil-works/pi-roam/v1/testing";
import { type PageStandIns, pageStandIns, standIn, standInValue } from "@earendil-works/pi-roam/v1/testing/page";
import { useThing } from "@earendil-works/pi-roam/v1/web";
import { waitFor } from "@testing-library/dom";
import { AddressKind, type Mailbox } from "../src/contract.ts";
import { AddressSettings } from "../src/web.tsx";

const pi = ids.workspace("pi");
const address = ids.thing("a1", AddressKind);
const NO_ROUTE = { value: undefined, inner: [], go: () => {}, replace: () => {} };

let page: PageStandIns | undefined;
afterEach(() => page?.close(context));

function Settings() {
	const hold = useThing(AddressKind, pi, address, ["mailbox"]);
	return hold.kind === "ready" ? (
		<AddressSettings held={hold.held} kept={null} readOnly={false} route={NO_ROUTE} thing={address} workspace={pi} />
	) : null;
}

async function opened(ticks: readonly ("read" | "edit")[], problem = "") {
	const mailbox = standInValue<Mailbox>({ address: "roam-lead", on: true, problem });
	page = await pageStandIns(
		{
			builtIns: ["things", "transcript", "mentions", "preferences"],
			tree: {
				workspace: pi,
				kind: ids.kind("pi.things.pi"),
				name: "Pi",
				things: [{ thing: address, kind: AddressKind.name, name: "phux address", ticks: [...ticks] }],
			},
			serve: [
				standIn(AddressKind, ({ self, answer }) => ({
					mailbox: () => mailbox.watch(self),
					setOn: async ({ on }) => {
						mailbox.set({ ...mailbox.value, on });
						return null;
					},
					rename: async ({ address: next }) => {
						mailbox.set({ ...mailbox.value, address: next });
						return null;
					},
					send: (args, ctx) => answer("send", args, ctx),
					agents: (args, ctx) => answer("agents", args, ctx),
				})),
			],
		},
		context,
	);
	page.render(<Settings />);
	return page;
}

it("turns receiving off, and renames the address", async () => {
	const on = await opened(["read", "edit"]);
	const field = await on.screen.findByDisplayValue("roam-lead");
	await on.user.clear(field);
	await on.user.type(field, "roam-core");
	await on.user.click(await on.screen.findByRole("button", { name: "Save address" }));
	await on.screen.findByText(/phux mail send roam-core -t roam -m/);
	await on.user.click(await on.screen.findByRole("switch"));
	await waitFor(() => assert.equal(on.screen.queryByText(/phux mail send/), null));
});

it("shows a reader the address and why nothing arrives, with nothing to change", async () => {
	const on = await opened(["read"], "phux isn't installed where Pi can find it");
	await on.screen.findByText("roam-lead");
	await on.screen.findByText(/Not receiving: phux isn't installed/);
	assert.equal(on.screen.queryByRole("textbox"), null);
});
