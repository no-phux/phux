import { expect, test } from "bun:test";
import { shared } from "./share.ts";

const root = "https://link.phux.computer/";
const server = "wss://box.test:7443";
const secret = "ac".repeat(32);
const link = `${root}?url=${server}#token=${secret}`;

test("session and chat links preserve the secret only in the fragment", () => {
  for (const kind of ["token", "ticket"]) {
    const page = shared(link.replace("token", kind));
    expect(page?.hash).toBe(`#${kind}=${secret}`);
    expect(page?.search).toBe(`?url=${server}`);
  }
});

test("other shares, enrollment links and ambiguous addresses never start the client", () => {
  for (const bad of [
    "a piece of text",
    link.replace("token", "enroll"),
    link.replace("computer/", "computer.invalid/"),
    link.replace("computer/", "computer/other"),
    link.replace(server, "ws://localhost"),
    link.replace(server, "wss://user:password@box.test"),
    link.replace(server, "wss://box.test%23secret"),
    link.replace(server, "wss://box.test?token=exposed"),
    link.replace(server, `${server}&url=wss://other.test`),
    link.replace("#token", "&token"),
    link.slice(0, -1),
    `${link}&ticket=${secret}`,
  ])
    expect(shared(bad)).toBeUndefined();
});
