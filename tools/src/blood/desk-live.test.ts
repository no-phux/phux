import { expect, test } from "bun:test";
import { counts, previewArgs, shown } from "./desk-live.ts";

test("mobile previews keep desktop launches unchanged and reject unknown devices", () => {
  expect(previewArgs()).toEqual([]);
  expect(previewArgs("phone")).toEqual(["--preview", "phone", "--size", "402x874"]);
  expect(previewArgs("duo")).toEqual(["--preview", "duo", "--size", "951x669"]);
  expect(() => previewArgs("tablet")).toThrow("phone or duo");
});

test("only what is built into the app starts it again", () => {
  for (const file of [
    "app/asked.blood",
    "native/mac/ask_mac.m",
    "patches/0001-x.patch",
    "package.blood",
  ])
    expect(counts(file)).toBe(true);
  // The compiler's store and what an editor puts beside a file would build without end.
  for (const file of [
    ".blood/store/x",
    "native/.blood/x",
    "app/.asked.blood.swp",
    "app/asked.blood~",
  ])
    expect(counts(file)).toBe(false);
  for (const file of ["scripts/open.desk", "app/asked_tests.blood", "README.md"])
    expect(counts(file)).toBe(false);
});

test("the app finds the display of the person, and nothing else of theirs", () => {
  const own = {
    HOME: "/home/me",
    PHUX_SOCKET: "/run/me/phux.sock",
    XDG_RUNTIME_DIR: "/run/me",
    WAYLAND_DISPLAY: "wayland-1",
    DISPLAY: ":0",
  };
  const env = shown(
    { HOME: "/tmp/x", PHUX_SOCKET: "/tmp/x/s", XDG_RUNTIME_DIR: "/tmp/x/run" },
    own,
  );
  expect(env).toMatchObject({
    HOME: "/tmp/x",
    PHUX_SOCKET: "/tmp/x/s",
    XDG_RUNTIME_DIR: "/tmp/x/run",
    WAYLAND_DISPLAY: "/run/me/wayland-1",
    DISPLAY: ":0",
  });
  expect(shown({}, {})["WAYLAND_DISPLAY"]).toBeUndefined();
});
