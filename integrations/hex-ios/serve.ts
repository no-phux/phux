#!/usr/bin/env bun
// Forward a Hex Shortcut's transcript to one dedicated OpenCode pane.
// `bun integrations/hex-ios/serve.ts --help`; see README.md.
import { main } from "../../tools/src/integrations/hex-ios.ts";

const code = main(process.argv.slice(2));
if (code !== undefined) process.exit(code);
