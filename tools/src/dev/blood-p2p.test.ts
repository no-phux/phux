import { expect, test } from "bun:test";
import { p2pName, readP2pPin } from "./blood-p2p.ts";

test("the checked-in pin is valid and covers every CI host", () => {
  const hosts = Object.keys(readP2pPin().bootstrap.archives).toSorted();
  expect(hosts).toEqual(["linux-arm64", "linux-x86_64", "macos-arm64"]);
});

test("a library is named by its target and its commit", () => {
  const pin = readP2pPin();
  const moved = { ...pin, commit: "0".repeat(40) };
  const names = [p2pName(pin, undefined), p2pName(pin, "ios-arm64"), p2pName(moved, undefined)];
  expect(new Set(names).size).toBe(3);
  expect(p2pName(pin, undefined)).toBe(names[0] ?? "");
});
