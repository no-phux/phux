import { expect, test } from "bun:test";
import { Link } from "../../../blood/web/page/link.ts";
import { aimOf, Socket, whyNot } from "./paired.ts";

test("the paired page uses the ordinary client and has no address or secret", () => {
  expect(aimOf()).toEqual({
    url: "", secret: "", ticket: "", session: "", shared: false, watches: false,
  });
});

test("without a connection the app speaks of the computer, not of a link or a browser", () => {
  expect(whyNot()).toContain("pair again");
  expect(whyNot()).not.toMatch(/link|browser/);
});

test("native frames reach the browser link byte for byte", () => {
  const socket = new Socket();
  const heard: number[][] = [];
  socket.addEventListener("message", (event) => {
    heard.push(Array.from(new Uint8Array((event as MessageEvent).data)));
  });
  expect(socket.readyState).toBe(Socket.CONNECTING);
  socket.receive("open");
  expect(socket.readyState).toBe(Socket.OPEN);
  socket.receive(btoa("\0\0\0\x02\xfe\xff"));
  expect(heard).toEqual([[0, 0, 0, 2, 254, 255]]);
});

test("a computer that refuses the phone says so and is not dialed again, a lost one is", () => {
  const page = globalThis as unknown as Record<string, unknown>;
  const was = [page.window, page.document, page.WebSocket];
  // As `install.ts` bundles it.
  Object.assign(page, { window: page, document: new EventTarget(), WebSocket: Socket });
  try {
    const heard: string[] = [];
    let dialed!: Socket;
    page.WebSocket = class extends Socket {
      constructor() {
        super();
        dialed = this;
      }
    };
    const none = () => {};
    const link = new Link(aimOf(), true, {
      opened: none, ask: none, heard: () => true, replaced: none, waits: none,
      lost: () => heard.push("lost"),
      refused: () => heard.push(whyNot()),
    });
    dialed.receive("open");
    dialed.receive("closed");
    link.dial();
    dialed.receive("open");
    dialed.receive("refused");
    expect(heard).toEqual(["lost", "The server refused this phone. Pair it again."]);
    link.end();
    new Socket();
    expect(whyNot()).toContain("No connection");
  } finally {
    [page.window, page.document, page.WebSocket] = was;
  }
});
