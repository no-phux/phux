import { expect, test } from "bun:test";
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
