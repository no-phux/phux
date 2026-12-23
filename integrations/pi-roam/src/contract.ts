// The phux address kind (`phux.mail.address`): one per session, made by a person. A session without one is unknown to
// phux: it has no address, takes no mail and its agent has no phux tools. Data only: every facet imports it.

import {
	admin,
	arr,
	bool,
	described,
	type IdOf,
	method,
	obj,
	opt,
	type Static,
	str,
	viewer,
} from "@earendil-works/pi-roam/v1";
import { messages } from "./messages.ts";
import { phuxMailPlugin } from "./plugin.ts";

/**
 * What every address starts with. Mail trusts the name a program gives, so the prefix is what keeps a session from
 * being set to someone else's name (`phall`) and reading their mail.
 */
export const ADDRESS_PREFIX = "roam-";

/** A session's phux address. */
export const Address = str({ min: 6, max: 64, pattern: "^roam-[a-z0-9]+([._-][a-z0-9]+)*$" });

/** Who mail goes to: `@7`, `pi@7`, a name, each also on another host (`hub/@7`). */
export const Recipient = str({
	min: 1,
	max: 128,
	pattern: "^([A-Za-z0-9._-]+/)?([A-Za-z0-9._-]*@[0-9]+|[A-Za-z0-9._-]+)$",
});

/** phux's own limit for one message, in bytes; its characters are at most as many. */
export const MESSAGE_MAX = 64 * 1024;

/** An address as people and the session's agent see it: `problem` says why no mail arrives now (`""`: none). */
export const Mailbox = obj({ address: Address, on: bool(), problem: str() });
export type Mailbox = Static<typeof Mailbox>;

/** A thread's name, as phux takes it. */
const Thread = str({ min: 1, max: 64, pattern: "^[A-Za-z0-9._-]+$" });

/** The thread of a message sent without one: phux needs a thread for each. */
export const DEFAULT_THREAD = "roam";

/** What the agent sends. */
export const Outgoing = obj({
	to: described(Recipient, "An address from `agents`, or the sender of a message you got."),
	message: str({ min: 1, max: MESSAGE_MAX }),
	thread: opt(
		described(Thread, "The thread to answer in, or a short name for a new one (letters, digits, `.`, `_`, `-`)."),
	),
});
export type Outgoing = Static<typeof Outgoing>;

/** Someone the agent can write to. */
export const Agent = obj({ to: str(), agent: str(), state: str(), about: str() });
export type Agent = Static<typeof Agent>;

/** What a send answers: phux's id for the message. */
export const Sent = obj({ id: str() });

export const AddressKind = phuxMailPlugin.thing("address", {
	version: 1,
	// Connecting a session to phux is a person's decision; the server also checks that the person owns the Pi.
	make: { atLeast: admin, for: "people" },
	placeAtLeast: admin,
	override: true,
	state: { mailbox: Mailbox },
	methods: {
		setOn: method(obj({ on: bool() })),
		rename: method(obj({ address: Address })),
		/** Sends as this address. `call` is the tool call's id: a call seen again sends nothing twice. */
		send: method(obj({ mail: Outgoing, call: str({ min: 1, max: 150 }) }), Sent),
		agents: method(obj({}), arr(Agent)),
	},
	ticks: {
		read: { label: messages.message("tickRead"), gives: ["mailbox"], atLeast: viewer },
		use: {
			label: messages.message("tickUse"),
			for: "agents",
			gives: ["read", "send", "agents"],
			atLeast: viewer,
		},
		edit: {
			label: messages.message("tickEdit"),
			for: "people",
			gives: ["read", "setOn", "rename"],
			atLeast: admin,
		},
	},
	input: obj({ address: opt(Address) }),
});

export type AddressId = IdOf<typeof AddressKind>;
export const AddressId = str<AddressId>();
