import { describe, expect, test } from "bun:test";
import { aimOf } from "./address.ts";
import { rowsIn, untilThere } from "./draw.ts";
import { carriers, letIn } from "./guest.ts";
import { bytesOf, mouseOf, pasteOf, type Press } from "./keys.ts";
import { listen } from "./pointer.ts";
import { whatItWaitsFor, whyNot } from "./refused.ts";
import { toldIn } from "./told.ts";
import { isUp } from "./typing.ts";

const SECRET = "0123456789abcdef".repeat(4);
const tab = (kept = new Map<string, string>()) => ({
  getItem: (name: string) => kept.get(name) ?? null,
  setItem: (name: string, value: string) => void kept.set(name, value),
});
const link = (url: string) =>
  aimOf(`https://link.phux.computer/?url=${encodeURIComponent(url)}#token=${SECRET}`, tab());

describe("the address", () => {
  test("a link says that it is one, and its secret is in no address that is dialed", () => {
    expect(link("wss://box.example:8787")).toEqual({
      url: "wss://box.example:8787/",
      secret: SECRET,
      ticket: "",
      session: "",
      watches: false,
      shared: true,
    });
  });
  test("an invitation is not tried, and says where it can be used", () => {
    const invitation = `https://phux.sh/connect?url=wss://box.example&name=plan#enroll=abc&token=${SECRET}`;
    expect(aimOf(invitation, tab())).toContain("phux chat join");
    expect(aimOf(invitation, tab())).not.toContain(SECRET);
  });
  test("nothing unencrypted goes to another computer", () => {
    for (const url of [
      "ws://box.example",
      "http://box.example",
      "javascript:1",
      "wss://a:b@box.example",
      "no",
    ])
      expect(link(url)).toBeString();
    expect(link("ws://127.0.0.1:9")).toMatchObject({ url: "ws://127.0.0.1:9/" });
  });
  test("without an address it is the server that the page is from, if that is this computer", () => {
    expect(aimOf(`http://127.0.0.1:9/#token=${SECRET}`, tab())).toMatchObject({
      url: "ws://127.0.0.1:9/ws",
      watches: false,
      shared: false,
    });
    expect(aimOf(`https://phux.sh/connect#token=${SECRET}`, tab())).toBeString();
  });
  test("a secret that is cut short, or in the open part, is none", () => {
    expect(aimOf(`http://127.0.0.1:9/#token=${SECRET.slice(1)}`, tab())).toBeString();
    expect(aimOf(`http://127.0.0.1:9/?token=${SECRET}`, tab())).toBeString();
  });
});

describe("a guest", () => {
  const TICKET = "fedcba9876543210".repeat(4);
  const HOST = "https://link.phux.computer/?url=wss://box.example";
  const invited = (from: ReturnType<typeof tab>, address = `${HOST}#ticket=${TICKET}`) => {
    const aim = aimOf(address, from);
    if (typeof aim === "string") throw new Error(aim);
    return aim;
  };
  test("hands in the ticket with a secret of its own, until it is let in", () => {
    const [here, aim] = [tab(), invited(tab())];
    expect(aim).toMatchObject({ ticket: TICKET, shared: true, watches: false });
    expect(aim.secret).toMatch(/^[0-9a-f]{64}$/);
    const both = ["phux.v1", `phux.ticket.${TICKET}`, `phux.bearer.${aim.secret}`];
    // The answer may be lost, and then the same two are tried again.
    expect([carriers(aim), carriers(aim)]).toEqual([both, both]);
    letIn(aim, here);
    expect(carriers(aim)).toEqual(["phux.v1", `phux.bearer.${aim.secret}`]);
  });
  test("keeps the connection when the tab has no room for its secret", () => {
    const here = tab();
    const aim = invited(here);
    here.setItem = () => {
      throw new DOMException("Storage full", "QuotaExceededError");
    };
    letIn(aim, here);
    expect(carriers(aim)).toEqual(["phux.v1", `phux.bearer.${aim.secret}`]);
    expect(aimOf(HOST, here)).toBeString();
  });
  test("comes in again after a reload, in this tab and to this computer alone", () => {
    const [here, aim] = [tab(), invited(tab())];
    // Nothing is kept of a ticket that was not taken.
    expect(aimOf(HOST, here)).toBeString();
    letIn(aim, here);
    expect(invited(here, HOST)).toMatchObject({ secret: aim.secret, ticket: "" });
    expect(aimOf(HOST, tab())).toBeString();
    expect(aimOf(HOST.replace("box", "other"), here)).toBeString();
    // Another link says itself what lets in.
    expect(invited(here, `${HOST}#token=${SECRET}`).secret).toBe(SECRET);
    expect(invited(here).secret).not.toBe(aim.secret);
  });
  test("what another link gives is not kept", () => {
    const kept = new Map<string, string>();
    letIn(invited(tab(), `${HOST}#token=${SECRET}`), tab(kept));
    expect(kept.size).toBe(0);
  });
  test("is not let in where other pages could read the secret, nor with half a ticket", () => {
    for (const host of ["phux.sh/connect/2", "docs.phux.sh"])
      expect(aimOf(`https://${host}/?url=wss://box.example#ticket=${TICKET}`, tab())).toContain(
        "link.phux.computer",
      );
    expect(aimOf(`${HOST}#ticket=${TICKET.slice(1)}`, tab())).toBeString();
    expect(aimOf(`https://link.phux.computer/#ticket=${TICKET}`, tab())).toBeString();
  });
});

const key = (key: string, more: Partial<Press> = {}): Press => ({
  key,
  code: "",
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  altGraph: false,
  ...more,
});

describe("keys", () => {
  test("text and what the browser needs is left to it", () => {
    for (const e of [
      key("a"),
      key("é"),
      key("c", { metaKey: true }),
      key("@", { altGraph: true, ctrlKey: true, altKey: true }),
      key("V", { ctrlKey: true, shiftKey: true, code: "KeyV" }),
      key("Shift", { shiftKey: true }),
    ])
      expect(bytesOf(e, false)).toBeUndefined();
  });
  test("keys without text and with modifiers go as Kitty has them", () => {
    expect(bytesOf(key("Enter"), false)).toBe("\r");
    expect(bytesOf(key("Enter", { shiftKey: true }), false)).toBe("\x1b[13;2u");
    expect(bytesOf(key("ArrowUp"), false)).toBe("\x1b[57352;1u");
    expect(bytesOf(key("a", { ctrlKey: true, code: "KeyA" }), false)).toBe("\x1b[97;5u");
    expect(bytesOf(key("с", { ctrlKey: true, code: "KeyC" }), false)).toBe("\x1b[1089::99;5u");
    expect(bytesOf(key("F5"), false)).toBe("\x1b[57368;1u");
  });
  test("Option writes letters on a Mac, and is Alt elsewhere", () => {
    expect(bytesOf(key("å", { altKey: true, code: "KeyA" }), true)).toBeUndefined();
    expect(bytesOf(key("a", { altKey: true, code: "KeyA" }), false)).toBe("\x1b[97;3u");
  });
  test("a paste cannot end itself", () => {
    expect(pasteOf("a\x1b[201~rm\n")).toBe("\x1b[200~arm\n\x1b[201~");
    expect(pasteOf("\x1b[20\x1b[201~1~rm")).toBe("\x1b[200~rm\x1b[201~");
  });
  test("the mouse is counted from one", () => {
    expect(mouseOf("up", 0, { col: 0, row: 4 }, key("", { ctrlKey: true }))).toBe("\x1b[<16;1;5m");
  });
});

test("rows come with their texts", () => {
  const words = [2, 1, 2, 5, 1, 0, 97, 0, 0, 0, 1, 0x80000000, 0, 0, 0, 0, 1, 2];
  const bytes = new Uint8Array(words.length * 4 + 2);
  words.forEach((n, i) => new DataView(bytes.buffer).setUint32(i * 4, n, true));
  bytes.set(new TextEncoder().encode("é"), words.length * 4);
  const rows = rowsIn(bytes);
  expect(rows).toMatchObject({ cols: 2, rows: 1, cursor: 2, shape: 5, texts: ["é"] });
  expect(rows.changed[0]?.cells[5]).toBe(0x80000000);
});

test("pictures stand where the cursor was put, and a question for the clipboard is no copy", () => {
  const told = toldIn(
    "\x1b[3;5H\x1b_Ga=p,i=7,p=1\x1b\\\x1b]52;c;?\x1b\\\x1b]52;c;aGk=\x07\x1b[?1003h",
  );
  expect(told).toEqual([
    {
      is: "picture",
      at: { col: 4, row: 2 },
      keys: new Map([
        ["a", "p"],
        ["i", "7"],
        ["p", "1"],
      ]),
      data: "",
    },
    { is: "copy", text: "hi" },
    { is: "motion", on: true },
  ]);
});

test("who the browser keeps from their own network is told what to allow", () => {
  for (const local of ["denied", "prompt"] as const) {
    expect(whyNot(local, false)).toContain("devices on your network");
    expect(whyNot(local, false)).toContain("allow it");
  }
  // One that never asks, or has the yes.
  for (const local of [undefined, "granted"] as const)
    expect(whyNot(local, false)).not.toContain("your network");
  for (const local of ["denied", "prompt", "granted", undefined] as const)
    expect(whyNot(local, false)).toMatch(/the link may be over, the computer may be off/i);
  expect(whyNot(undefined, true)).toContain("works once");
  expect(whyNot(undefined, false)).not.toContain("once");
});

test("who waits for the first connection is told of the browser's question, if there is one", () => {
  expect(whatItWaitsFor("prompt")).toContain("allow it");
  for (const local of ["denied", "granted", undefined] as const)
    expect(whatItWaitsFor(local)).toBe("Connecting.");
});

test("what fails to load is asked for again, ever later, until it is there", async () => {
  const waits: number[] = [];
  let left = 7;
  const load = () => (left-- > 0 ? Promise.reject(new Error("gone")) : Promise.resolve("font"));
  const got = await new Promise<string>((there) =>
    untilThere(load, there, (then, ms) => {
      waits.push(ms / 1000);
      then();
    }),
  );
  expect(got).toBe("font");
  expect(waits).toEqual([10, 20, 40, 80, 160, 300, 300]);
});

test("a phone's keyboard is told by the height, and not by a turned phone or a line of words above it", () => {
  const [tall, short] = [
    { width: 400, height: 800 },
    { width: 400, height: 500 },
  ];
  expect(isUp(false, tall, short)).toBeTrue();
  expect(isUp(true, short, tall)).toBeFalse();
  expect(isUp(true, short, { width: 400, height: 460 })).toBeTrue();
  expect(isUp(true, short, { width: 800, height: 150 })).toBeTrue();
  expect(isUp(false, tall, { width: 800, height: 350 })).toBeFalse();
});

test("a finger leaves the focus where it is on Android, and the browser does as before elsewhere", () => {
  const stubs = {
    window: { setTimeout: () => 0 },
    cancelAnimationFrame: () => undefined,
    navigator: { userAgent: "" },
  };
  const before = Object.getOwnPropertyDescriptors(globalThis);
  /** Whether the browser may do its own with a press. */
  const press = (userAgent: string, pointerType: string) => {
    stubs.navigator.userAgent = userAgent;
    const screen = Object.assign(new EventTarget(), { setPointerCapture: () => undefined });
    listen(screen as unknown as HTMLElement, {
      cellAt: () => ({ col: 0, row: 0 }),
      height: () => 10,
      type: () => undefined,
      motion: () => false,
      tapped: () => undefined,
    });
    const e = new Event("pointerdown", { cancelable: true });
    return screen.dispatchEvent(Object.assign(e, { pointerType, button: 0 }));
  };
  try {
    for (const [name, value] of Object.entries(stubs))
      Object.defineProperty(globalThis, name, { configurable: true, value });
    expect(press("Linux; Android 15", "touch")).toBeFalse();
    expect(press("Linux; Android 15", "mouse")).toBeTrue();
    expect(press("iPhone; CPU iPhone OS 27_0 like Mac OS X", "touch")).toBeTrue();
  } finally {
    for (const name of Object.keys(stubs)) {
      const was = before[name as keyof typeof before];
      if (was === undefined) Reflect.deleteProperty(globalThis, name);
      else Object.defineProperty(globalThis, name, was);
    }
  }
});
