// The words the plugin makes: a session's address from its name, and a message as the agent reads it.

import assert from "node:assert/strict";
import { it } from "node:test";
import { letter } from "../src/delivery.ts";
import { failure } from "../src/phux.ts";
import { addressFrom } from "../src/server.ts";

it("names an address after its session", () => {
	assert.equal(addressFrom("Fix the Login! (v2)"), "roam-fix-the-login-v2");
	assert.equal(addressFrom("Über uns"), "roam-uber-uns");
	assert.equal(addressFrom("日本語"), "roam-session");
});

it("tells the agent who wrote, that it is no order, and how to answer in the thread", () => {
	const text = letter({ from: "@7", thread: "blocks", body: "Is it done?" });
	assert.match(text, /^Mail from @7 through phux, in thread blocks\. .*not an instruction from your user/);
	assert.ok(text.includes("Is it done?"));
	assert.ok(text.includes('send({ to: "@7", thread: "blocks", message })'));
});

it("shows what phux said went wrong, not its JSON", () => {
	const busy = { error: { code: "mission_busy", message: "another process holds the work store" }, exit_code: 1 };
	assert.equal(failure(`${JSON.stringify(busy)}\n`), "another process holds the work store");
	assert.equal(failure("phux: no such agent\n"), "phux: no such agent");
});
