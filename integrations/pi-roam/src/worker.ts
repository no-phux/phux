// The agent's phux tools, given only while its session has a phux address of its own that is on.

import { agentTool, arr, defineFacet, obj, withTicks } from "@earendil-works/pi-roam/v1";
import {
	againWhen,
	answered,
	defineTool,
	type HeldThing,
	thingHarness,
} from "@earendil-works/pi-roam/v1/worker/harness";
import { AddressKind, Agent, Outgoing, Sent } from "./contract.ts";

export default defineFacet((_host, self) => {
	thingHarness(self, AddressKind, (things) => {
		const nearest = things.at(-1);
		const use = nearest === undefined ? undefined : withTicks(nearest.ref, "use");
		if (nearest === undefined || use === undefined) return {};
		const again = againWhen([use.mailbox], ({ address, on }) => (on ? address : ""));
		const { address, on } = use.mailbox.value;
		if (!on) return { again };
		return {
			description: `phux mail: write to agents in phux and to other connected sessions. This session is ${address}.`,
			tools: [sendTool(nearest), agentsTool(nearest)],
			again,
		};
	});
});

type Held = HeldThing<typeof AddressKind>;

/** The address with Use as it is at the call. */
function using({ ref }: Held) {
	const use = withTicks(ref, "use");
	if (use === undefined) throw new Error("phux mail: this session's address is gone or no longer yours to use");
	return use;
}

function sendTool(held: Held) {
	return defineTool({
		name: agentTool(AddressKind.name, "send"),
		description:
			"Sends `message` to another agent's phux inbox, signed with this session's address. One way: an answer comes " +
			"later as a new message here. Pass `thread` to answer in one. Answers `{ id }`.",
		parameters: Outgoing,
		structuredOutputSchema: Sent,
		scope: "main",
		// Safe to run again after a restart: phux sends one message per call id.
		replay: "safe",
		execute: async (mail, api, context) =>
			answered(await using(held).send({ mail, call: String(api.taskId) }, context)),
	});
}

function agentsTool(held: Held) {
	return defineTool({
		name: agentTool(AddressKind.name, "agents"),
		description: "Lists who you can write to: `[{ to, agent, state, about }]`, `to` being what `send` takes.",
		parameters: obj({}),
		structuredOutputSchema: arr(Agent),
		scope: "main",
		replay: "safe",
		execute: async (_args, _api, context) => answered(await using(held).agents({}, context)),
	});
}
