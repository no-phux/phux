import { cpSync, existsSync, readFileSync, writeFileSync, appendFileSync } from "node:fs";
import { join } from "node:path";
import {
  androidUi,
  compilerPath,
  exclusively,
  WORK,
  workspace,
} from "../../../../tools/src/blood/desk.ts";

// Blood links the host and phone together. Keep the Android-only FFI and
// copied renderer inside the generated package; workspace() resets it.
function build(kit: string) {
  const phone = join(WORK, "phone");
  const ui = join(WORK, "pkg/ui");
  for (const pattern of ["*.h", "mac/*.h"])
    for (const file of new Bun.Glob(pattern).scanSync({ cwd: ui }))
      cpSync(join(ui, file), join(phone, file));
  for (const file of ["host", "AndroidApp.h"])
    cpSync(join(androidUi(), file), join(phone, "android", file), { recursive: true });
  cpSync(join(import.meta.dir, "view.c"), join(phone, "view.c"));
  const manifest = join(phone, "package.blood");
  const text = readFileSync(manifest, "utf8");
  const linked = text.replace(
    'symbols: ["phux_*"]',
    `symbols: ["phux_*", "JNI_OnLoad"]
    common: Link {
      c_sources: ["view.c", "android/host/native_activity.c", "android/host/vulkan_android.c",
          "android/host/vulkan_text_android.c", "android/host/text_android.c", "android/host/text_atlas_android.c"]
      c_flags: ["-std=c23", "-DBLOOD_ANDROID_VIEW"]
      libs: ["android", "log", "m", "dl"]
    }`,
  );
  if (text === linked) throw new Error("Missing phone FFI declaration");
  writeFileSync(manifest, linked);
  const out = join(kit, "jniLibs/arm64-v8a/libphux_workspace.so");
  // CI selects a host clang for WebAssembly. Android needs the NDK driver
  // and its sysroot, which Blood selects when no override is present.
  const env: NodeJS.ProcessEnv = { BLOOD_JOBS: "4", ...process.env };
  delete env["BLOOD_CC"];
  const run = Bun.spawnSync(
    [
      compilerPath(),
      "build",
      "phone",
      "--release",
      "--target",
      "android-arm64",
      "--emit",
      "cdylib",
      "--emit-header",
      join(phone, "Phone.h"),
      "-o",
      out,
    ],
    {
      cwd: phone,
      stdio: ["inherit", "inherit", "inherit"],
      env,
    },
  );
  if (run.exitCode !== 0) throw new Error("Android workspace build failed");
  for (const file of ["JetBrainsMonoNLNerdFontMono-Regular.ttf", "PhuxMarks.ttf"])
    cpSync(join(WORK, "..", file), join(kit, "assets/fonts", file));
}

export function installWorkspace(kit: string) {
  exclusively(() => {
    workspace();
    if (existsSync(join(kit, "jniLibs/arm64-v8a"))) {
      try {
        build(kit);
      } finally {
        workspace();
      }
    }
    cpSync(join(androidUi(), "java"), join(kit, "java"), { recursive: true });
    for (const file of new Bun.Glob("*.java").scanSync({ cwd: import.meta.dir }))
      cpSync(join(import.meta.dir, file), join(kit, "java/dev/phux/phone", file));
    appendFileSync(
      join(kit, "proguard-rules.pro"),
      "-keep class org.bloodlang.ui.BloodView { native <methods>; }\n-keep class dev.phux.phone.Workspace { *; }\n",
    );
  });
}
