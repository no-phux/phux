import { expect, test } from "bun:test";
import { buildOf } from "./packed-server.ts";

test("an archive of each channel can be tried, one of a numbered release too", () => {
  const commit = "a".repeat(40);
  expect(buildOf(`phux-blood.${commit}-x86_64-unknown-linux-gnu.tar.gz`)).toEqual({
    channel: "blood",
    commit,
  });
  expect(buildOf(`phux-next.${commit}-aarch64-apple-darwin.tar.gz`)).toEqual({
    channel: "next",
    commit,
  });
  expect(buildOf("phux-v2.0.3-aarch64-apple-darwin.tar.gz")).toEqual({
    channel: "next",
    commit: "",
  });
});
