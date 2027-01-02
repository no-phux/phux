// Builds `phux-voice` (`blood/voice`), which turns speech into text for the desktop app. The engine and the code around
// it come from Hex, at the commit in `.config/hex.json`; `audio` is Blood's own, at the commit of our compiler.
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { step, sha256 } from "../dev/blood.ts";
import { output } from "../dev/shell.ts";
import { Failure } from "../lib/command.ts";
import { download } from "../lib/download.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { bloodPackage, cacheDirectory, compilerPath } from "./desk.ts";
import { withLock } from "./lock.ts";

const OURS = join(ROOT, "blood/voice");
const PIN = ".config/hex.json";
export const VOICE_WORK = join(ROOT, "blood/.work/voice");
/** What of Hex's `libs/hex_host` hears and writes. The rest of it is Hex's own app. */
export const HOST_FILES = [
  "asr_engine.blood",
  "asr_shim.c",
  "linux/audio_close_linux.h",
  "linux/audio_linux.c",
  "linux/linux_util.h",
  "linux/util_linux.c",
  "mac/audio_mac.m",
  "mac/audio_processes.h",
  "mac/blood_parakeet_dec.c",
  "mac/blood_parakeet_dec.h",
  "mac/blood_parakeet_sme2.c",
  "mac/hex_host.h",
  "mac/transcribe_parakeet_hooks.h",
  "mac/transcribe_parakeet_hooks.m",
];
const DSP_HEADER = "libs/hex_dsp/hex_dsp.h";
const TARGETS: Record<string, string> = {
  "Darwin/arm64": "macos-arm64",
  "Linux/x86_64": "linux-x86_64",
  "Linux/aarch64": "linux-arm64",
};

export interface HexPin {
  readonly commit: string;
  /** Where Hex keeps the engine that it built for a Mac. */
  readonly mac: string;
}

export function parseHexPin(text: string): HexPin {
  const root = table(JSON.parse(text));
  const commit = str(root["commit"]) ?? "";
  const mac = str(root["mac"]) ?? "";
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Failure(`${PIN}: commit must be a full commit id`);
  if (!mac.startsWith("https://github.com/anomalyco/"))
    throw new Failure(`${PIN}: mac must be a release of anomalyco`);
  return { commit, mac };
}

/** Hex at the pinned commit, fetched once for this machine. Git checks that it is that commit. */
function source({ commit }: HexPin): string {
  const directory = join(cacheDirectory(), `hex-${commit.slice(0, 10)}`);
  if (existsSync(join(directory, DSP_HEADER))) return directory;
  status("info", `fetching Hex ${commit.slice(0, 10)}`);
  mkdirSync(directory, { recursive: true });
  const url = "https://github.com/anomalyco/hex.git";
  step(["git", "init", "-q"], directory);
  step(
    ["git", "sparse-checkout", "set", "libs/hex_asr", "libs/hex_dsp", "libs/hex_host", "scripts"],
    directory,
  );
  const within = { cwd: directory };
  download(["git", "fetch", "-q", "--depth", "1", "--filter=blob:none", url, commit], within);
  // This fetches the files themselves.
  download(["git", "checkout", "-q", commit], within);
  return directory;
}

/** The speech engine for this machine, as Hex builds or keeps it: `include`, `lib`, and on a Mac `metallib`. */
function engine(hex: string, pin: HexPin): string {
  const target = TARGETS[`${output(["uname", "-s"])}/${output(["uname", "-m"])}`];
  if (target === undefined) throw new Failure("the voice cannot be built for this machine");
  const built = join(cacheDirectory(), `hex-engine-${pin.commit.slice(0, 10)}-${target}`);
  if (existsSync(join(built, "lib/libtranscribe.a"))) return built;
  const stage = mkdtempSync(`${built}.`);
  try {
    if (target === "macos-arm64") fetchForMac(hex, pin, stage);
    else {
      if (Bun.which("cmake") === null)
        throw new Failure("install cmake, which builds the speech engine");
      status("info", "building the speech engine, once for this machine");
      step(
        [
          "bash",
          "scripts/build-transcribe.sh",
          target,
          "--jobs",
          "8",
          "--out",
          join(stage, "transcribe"),
        ],
        hex,
      );
    }
    renameSync(join(stage, "transcribe"), built);
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  return built;
}

function fetchForMac(hex: string, { mac }: HexPin, stage: string): void {
  const said = output([
    "bash",
    join(hex, "scripts/install-toolchain.sh"),
    "--print-transcribe-pin",
  ]);
  const [revision, digest] = said.split(" ");
  const archive = join(stage, "engine.tar.gz");
  const url = `${mac}/transcribe-${revision}-macos-arm64.tar.gz`;
  step(
    [
      "curl",
      "-fsSL",
      "--retry",
      "3",
      "--retry-all-errors",
      "--connect-timeout",
      "20",
      url,
      "-o",
      archive,
    ],
    stage,
  );
  if (sha256(archive) !== digest) throw new Failure(`${url}: checksum mismatch`);
  step(["tar", "-xzf", archive], stage);
}

/** Puts the workspace together: our two packages, and what Hex and Blood give. */
export function voiceWorkspace(): void {
  const pin = parseHexPin(readFileSync(join(ROOT, PIN), "utf8"));
  const hex = source(pin);
  const made = engine(hex, pin);
  const copy = (from: string, to: string, ...more: string[]) => {
    mkdirSync(join(VOICE_WORK, to), { recursive: true });
    step(
      ["rsync", "-a", "--checksum", "--delete", "--exclude=.blood", ...more, `${from}/`, `${to}/`],
      VOICE_WORK,
    );
  };
  copy(OURS, "voice", "--exclude=/host", "--exclude=/workspace");
  copy(
    join(OURS, "host"),
    "host",
    "--exclude=/vendor",
    ...HOST_FILES.map((file) => `--exclude=/${file}`),
  );
  copy(join(hex, "libs/hex_asr"), "hex_asr", "--exclude=*_tests.blood");
  copy(
    bloodPackage("audio"),
    "audio",
    "--exclude=tests",
    "--exclude=sfx",
    "--exclude=verify",
    "--exclude=*_tests.blood",
  );
  copy(made, "host/vendor/transcribe");
  // Beside the engine the linker finds this one first, so the program needs no C++ library of a newer system.
  if (process.platform === "linux")
    copyFileSync(
      output(["cc", "-print-file-name=libstdc++.a"]),
      join(VOICE_WORK, "host/vendor/transcribe/lib/libstdc++.a"),
    );
  // The C for a Mac takes types from it. The library itself is Hex's faster way, and without it the engine uses its own.
  mkdirSync(join(VOICE_WORK, "hex_dsp"), { recursive: true });
  copyFileSync(join(hex, DSP_HEADER), join(VOICE_WORK, "hex_dsp/hex_dsp.h"));
  const notices = ["LICENSE", "THIRD_PARTY_NOTICES.md"].map((file) =>
    readFileSync(join(hex, file), "utf8"),
  );
  writeFileSync(join(VOICE_WORK, "hex-notices.md"), `# Hex\n\n${notices.join("\n")}`);
  const files = HOST_FILES.map((file) => `./${file}`);
  step(
    ["rsync", "-a", "--checksum", "--relative", ...files, `${VOICE_WORK}/host/`],
    join(hex, "libs/hex_host"),
  );
  step(["rsync", "-a", "--checksum", join(OURS, "workspace/workspace.blood"), VOICE_WORK], ROOT);
}

/** Runs the compiler on the voice in that workspace. Answers its status. */
export function voice(args: string[]): number {
  mkdirSync(VOICE_WORK, { recursive: true });
  return withLock(join(ROOT, "blood/.work/voice.lock"), () => {
    voiceWorkspace();
    const run = Bun.spawnSync(["nice", "-n", "10", compilerPath(), ...args], {
      cwd: join(VOICE_WORK, "voice"),
      env: { BLOOD_JOBS: "4", ...process.env },
      stdio: ["inherit", "inherit", "inherit"],
    });
    return run.exitCode ?? 1;
  });
}
