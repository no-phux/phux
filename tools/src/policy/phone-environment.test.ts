import { expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { repoPath } from "../lib/repo.ts";

const PHONE = readFileSync(repoPath("clients/rune/ios/phone.sh"), "utf8");
const APPLE = readFileSync(repoPath("dev/lib/apple-toolchain-env.sh"), "utf8");
const VERSIONS = readFileSync(repoPath("clients/rune/ios/phone-version.py"), "utf8");

function environment(
  installed: boolean,
  body = "/usr/bin/env",
  exitCode = 0,
): Record<string, string> {
  const root = mkdtempSync(join(tmpdir(), "phone-env-"));
  const script = join(root, installed ? "bin/phone.sh" : "clients/rune/ios/phone.sh");
  const helper = join(
    root,
    installed ? "bin/apple-toolchain-env.sh" : "dev/lib/apple-toolchain-env.sh",
  );
  mkdirSync(dirname(script), { recursive: true });
  mkdirSync(dirname(helper), { recursive: true });
  writeFileSync(helper, APPLE);
  writeFileSync(join(dirname(script), "phone-version.py"), VERSIONS);
  writeFileSync(script, PHONE.replace(/\nmain "\$@"\s*$/, `\n${body}\n`));
  try {
    const result = Bun.spawnSync(["/bin/bash", script], {
      env: {
        ...process.env,
        HOME: root,
        PATH: `/nix/store/stale/bin:${process.env["PATH"]}`,
        RUNE_PHONE_REPO: repoPath("."),
        RUNE_PHONE_CONFIG: join(root, "private.json"),
        IN_NIX_SHELL: "",
        CC: "/nix/store/stale/cc",
        SDKROOT: "/nix/store/stale/sdk",
        DEVELOPER_DIR: "/nix/store/stale/developer",
        NIX_LDFLAGS: "-L/nix/store/stale/lib",
        RUSTFLAGS: "-L/nix/store/stale/lib",
        RUSTC_WRAPPER: "/nix/store/stale/wrapper",
        CARGO_TARGET_DIR: "/other/worktree/target",
        PHUX_SOCKET: "/production/socket",
      },
    });
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(exitCode);
    const stdout = result.stdout.toString();
    return Object.fromEntries(
      stdout
        .trim()
        .split("\n")
        .map((line) => {
          const split = line.indexOf("=");
          return [line.slice(0, split), line.slice(split + 1)];
        }),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("phone private state is created with an owner-only umask", () => {
  const env = environment(
    false,
    'umask 022\nmain --help >/dev/null\nprintf "MASK=%s\\n" "$(umask)"',
  );
  expect(env["MASK"]).toBe("0077");
});

test("historical CI-only policies are refused before touching the source worktree", () => {
  const env = environment(
    false,
    `
rev=14705c274 short=historical
qualify_source
echo REACHED=yes
`,
    1,
  );
  expect(env["REACHED"]).toBeUndefined();
});

for (const entry of ["deliver main", "install"]) {
  test(`${entry} cannot bypass failed native qualification`, () => {
    const env = environment(
      false,
      `
git() { echo main; }
marketing() { echo 0.1.88; }
build_number() { echo 1.52.0; }
installed() { echo "0.1.80 1.48.1"; }
qualify_source() { echo QUALIFIED=no; return 1; }
make_build() { echo BUILT=yes; }
version=0.1.88 build=1.52.0 rev=main short=main out="$HOME/out"
${entry}
`,
      1,
    );
    expect(env["QUALIFIED"]).toBe("no");
    expect(env["BUILT"]).toBeUndefined();
  });
}

test("phone watcher rejects a different clone before switching its checkout", () => {
  const env = environment(
    true,
    `
RUNE_PHONE_SRC="$HOME/other"
mkdir -p "$RUNE_PHONE_SRC"
command git init -q "$RUNE_PHONE_SRC"
git() { return 0; }
die() { echo "REFUSED=$*"; exit 1; }
rev=main
qualify_source
`,
    1,
  );
  expect(env["REFUSED"]).toContain("linked worktree");
});

test("the default delivery ignores inherited local qualification", () => {
  const env = environment(
    false,
    `
load_config() { :; }
git() { return 0; }
newest_green() { echo main; }
deliver() { echo MODE=$local_mode; }
local_mode=true main
`,
  );
  expect(env["MODE"]).toBe("false");
});

test("an unreadable checkout cannot qualify", () => {
  const env = environment(
    true,
    `
die() { echo "REFUSED=$*"; exit 1; }
require_clean "$HOME/missing" 2>/dev/null
`,
    1,
  );
  expect(env["REFUSED"]).toContain("cannot inspect");
});

test("local delivery tests the fetched main without consulting Actions", () => {
  const env = environment(
    true,
    `
git() { case "$1" in fetch) return 0 ;; rev-parse) echo latest ;; *) exit 2 ;; esac; }
gh() { exit 3; }
deliver() { echo "MODE=$local_mode"; echo "TARGET=$1"; }
local_delivery
`,
  );
  expect(env["MODE"]).toBe("true");
  expect(env["TARGET"]).toBe("latest");
});

test("an unchanged main retries the signed build without requiring Actions", () => {
  const env = environment(
    true,
    `
mkdir -p "$home/out/previous"
echo previous > "$home/built"
echo previous > "$home/out/previous/rev"
git() { case "$1" in fetch|merge-base|diff) return 0 ;; rev-parse) echo latest ;; *) exit 2 ;; esac; }
gh() { exit 3; }
deliver() { echo "TARGET=$1"; }
local_delivery
`,
  );
  expect(env["TARGET"]).toBe("previous");
});

test("a failed local qualification invalidates the previous receipt and stops delivery", () => {
  const env = environment(
    true,
    `
mkdir -p "$home/qualification"
echo previous > "$home/qualification/passed"
git() { return 0; }
local_proof() { return 1; }
rev=latest short=latest
trap 'if [[ -e "$home/qualification/passed" ]]; then echo RECEIPT=yes; fi' EXIT
qualify_local "$HOME"
echo BUILT=yes
`,
    1,
  );
  expect(env["RECEIPT"]).toBeUndefined();
  expect(env["BUILT"]).toBeUndefined();
});

for (const failure of ["none", "quic", "wss"]) {
  test(`local proof requires both native transports (failure: ${failure})`, () => {
    const env = environment(
      true,
      `
home="$HOME" rev=latest short=latest
mkdir "$HOME/clients" "$HOME/clients/rune" "$home/qualification"
git() { return 0; }
cargo() {
    case "$1 $2" in
        "build --locked") echo '{"reason":"compiler-artifact","target":{"name":"phux"},"executable":"/bin/bash"}' ;;
        "test --locked") echo TEST >> "$HOME/steps" ;;
        "xtask ios")
            if [[ "$3" == build ]]; then echo SIM >> "$HOME/steps"; return; fi
            [[ "$7" == "$home/qualification/phux" && -x "$7" ]] || exit 2
            echo "$9" >> "$HOME/steps"
            [[ "$9" != "${failure}" ]] ;;
        *) return 1 ;;
    esac
}
trap 'echo "STEPS=$(paste -sd, "$HOME/steps")"' EXIT
local_proof "$HOME"
`,
      failure === "none" ? 0 : 1,
    );
    expect(env["STEPS"]).toBe(failure === "quic" ? "TEST,SIM,quic" : "TEST,SIM,quic,wss");
  });
}

test("phone packaging stages deployment modes without changing the private profile", () => {
  const env = environment(
    false,
    `
umask 077
home="$HOME/private" out="$HOME/private/out/main"
profile="$HOME/private/original.mobileprovision"
site="$HOME/private/site/scheduled" base=https://phone.invalid/scheduled/
version=0.1.88 build=1.52.0 rev=main short=main identity=fixture keychain= udid=fixture
RUNE_PHONE_SRC="$HOME/isolated"
mkdir -p "$RUNE_PHONE_SRC/clients/rune" "$site"
printf profile >"$profile"
cargo() {
    local dest kind="$3"
    while [[ "$#" -gt 0 ]]; do
        if [[ "$1" == --out ]]; then dest="$2"; break; fi
        shift
    done
    printf "MASK_%s=%s\\n" "$kind" "$(umask)"
    mkdir -p "$dest/site"
    printf '{"revision":"main","target":"aarch64-apple-ios","profile":"release"}' >"$dest/build.json"
    printf fixture-ipa >"$dest/site/PhuxRune.ipa"
}
curl() { cat "$out/ota/site/PhuxRune.ipa"; }
# A Mac has shasum on the script's PATH; a Linux may have only sha256sum there.
command -v shasum >/dev/null || shasum() { shift 2; sha256sum "$@"; }
plutil() { printf "STAMP_KEY=%s\\nSTAMP_REV=%s\\n" "$2" "$4"; }
make_build
cat "$out/build.log" "$out/package.log"
python3 - "$profile" "$out/profile.mobileprovision" "$out" <<'PY'
import os, sys
for name, path in zip(("ORIGINAL", "STAGED", "PRIVATE_OUT"), sys.argv[1:]):
    print(name + "=" + oct(os.stat(path).st_mode & 0o777))
print("PROFILE_BYTES_EQUAL=" + str(open(sys.argv[1], "rb").read() == open(sys.argv[2], "rb").read()))
PY
`,
  );
  expect(env["MASK_build"]).toBe("0022");
  expect(env["MASK_package-ota"]).toBe("0022");
  expect(env["ORIGINAL"]).toBe("0o600");
  expect(env["STAGED"]).toBe("0o644");
  expect(env["PRIVATE_OUT"]).toBe("0o700");
  expect(env["PROFILE_BYTES_EQUAL"]).toBe("True");
  expect(env["STAMP_KEY"]).toBe("PhuxRuneSourceRevision");
  expect(env["STAMP_REV"]).toBe("main");
});

const VERSION_CASES = [
  ["0.1.88", "1.52.0", "0.1.82", "1.48.47", "older"],
  ["0.1.88", "1.52.0", "0.1.88", "1.52.0", "current"],
  ["0.1.88", "1.52.0", "0.1.89", "1.48.47", "newer"],
  ["0.1.88", "1.52.0", "0.1.82", "1.53.0", "newer"],
  ["0.1.88", "1.52.0", "0.1.88", "1.51.99", "older"],
  ["0.1.88", "1.52.0", "0.1.87", "1.52.0", "older"],
  ["0.1.88", "1.52.0", "0.1.88.0", "1.52", "current"],
  ["0.1.88", "1.52.0", "00.01.088", "01.052.000", "current"],
  ["0.1.88", "1.52.0", "", "", "unknown"],
  ["0.1.88", "1.52.0", "null", "null", "unknown"],
  ["0.1.88", "1.52.0", "0.1.88", "1.52.x", "unknown"],
  ["0.1.88", "1.52.0", "0.1.88 ", "1.52.0", "unknown"],
];
for (const [version, build, haveVersion, haveBuild, wanted] of VERSION_CASES) {
  test(`phone version state ${version}/${build} versus ${haveVersion}/${haveBuild}`, () => {
    const result = Bun.spawnSync([
      "python3",
      repoPath("clients/rune/ios/phone-version.py"),
      version!,
      build!,
      haveVersion!,
      haveBuild!,
    ]);
    expect(result.exitCode).toBe(0);
    expect(result.stdout.toString().trim()).toBe(wanted!);
  });
}

for (const installed of [false, true]) {
  test(`phone ${installed ? "installed watcher" : "repository entrypoint"} uses a native environment`, () => {
    const env = environment(installed);
    expect(env["PATH"]?.split(":").slice(0, 4)).toEqual(["/usr/bin", "/bin", "/usr/sbin", "/sbin"]);
    expect(env["PATH"]).not.toContain("/nix/store/");
    for (const name of [
      "CC",
      "SDKROOT",
      "DEVELOPER_DIR",
      "NIX_LDFLAGS",
      "RUSTFLAGS",
      "RUSTC_WRAPPER",
      "CARGO_TARGET_DIR",
      "PHUX_SOCKET",
    ]) {
      expect(env[name]).toBeUndefined();
    }
    expect(env["RUNE_PHONE_CONFIG"]).toEndWith("/private.json");
  });
}

test("newest_green intersects green ci.yml and rune-macos.yml push runs", () => {
  const env = environment(
    false,
    `
git() { echo "https://github.com/no-phux/phux.git"; }
gh() {
    if [[ "$*" == *"ci.yml"* ]]; then
        printf '[{"headSha":"tip-pending-mac","conclusion":"success"},{"headSha":"tip-failed-mac","conclusion":"success"},{"headSha":"qualified-sha","conclusion":"success"}]'
    else
        printf '[{"headSha":"tip-pending-mac","conclusion":null},{"headSha":"tip-failed-mac","conclusion":"failure"},{"headSha":"qualified-sha","conclusion":"success"}]'
    fi
}
printf "NEWEST=%s\\n" "$(newest_green)"
`,
  );
  expect(env["NEWEST"]).toBe("qualified-sha");
});

test("watch fast-exits without git fetch when newest qualified sha is already delivered", () => {
  const env = environment(
    false,
    `
home="$HOME/state"
mkdir -p "$home"
echo "already-delivered" >"$home/delivered"
green_candidates() { echo "already-delivered"; }
git() { echo "FETCHED=yes"; return 0; }
deliver() { echo "DELIVERED=yes"; }
watch
echo "DONE=yes"
`,
  );
  expect(env["FETCHED"]).toBeUndefined();
  expect(env["DELIVERED"]).toBeUndefined();
  expect(env["DONE"]).toBe("yes");
});

test("watch skips cheap unqualified tip and delivers the newest qualified candidate", () => {
  const env = environment(
    false,
    `
home="$HOME/state"
mkdir -p "$home"
green_candidates() { printf 'docs-only-tip\\nqualified-sha\\n'; }
git() { return 0; }
qualify_source() { [[ "$rev" == "qualified-sha" ]]; }
deliver() { printf "DELIVERED=%s\\n" "$1"; }
watch
`,
  );
  expect(env["DELIVERED"]).toBe("qualified-sha");
});
