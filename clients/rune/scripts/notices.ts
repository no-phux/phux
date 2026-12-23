/**
 * Print the third-party notice the phux app ships, over this workspace's Cargo
 * graph.
 *
 * Usage: bun clients/rune/scripts/notices.ts TARGET [FEATURES] > THIRD-PARTY-NOTICES.txt
 *
 * FEATURES is the build's Cargo feature list (`opencode-view,plugin-ui`), so a build
 * with an optional feature lists the crates that feature links.
 */
import { dirname, resolve } from "node:path";
import {
  canonicalLicenses,
  renderNotices,
  shippedCrates,
} from "./third-party.ts";
import { engineNotice, identityNotices, runeNoticeReader } from "./notice-texts.ts";

const [target, features = ""] = process.argv.slice(2);
if (target === undefined) throw new Error("usage: notices.ts TARGET [FEATURES]");
const manifest = resolve(dirname(import.meta.path), "../Cargo.toml");
const metadata = Bun.spawnSync(
  [
    "cargo",
    "metadata",
    "--locked",
    "--format-version",
    "1",
    "--filter-platform",
    target,
    "--manifest-path",
    manifest,
    ...(features === "" ? [] : ["--features", features]),
  ],
  { stderr: "inherit" },
);
if (!metadata.success) throw new Error("cargo metadata failed");
const canonical = canonicalLicenses();
const crates = shippedCrates(metadata.stdout.toString());
const read = runeNoticeReader(crates, canonical);
process.stdout.write(
  renderNotices(crates, read, "Phux") + identityNotices() + engineNotice(),
);
