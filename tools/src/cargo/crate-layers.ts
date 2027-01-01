import { report } from "../lib/expect.ts";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";

// Lowest to highest. Keep the groups in ARCHITECTURE.md in step with this list.
const LAYERS = [
  { name: "model and wire", crates: ["phux-core", "phux-protocol"] },
  {
    name: "shared libraries",
    crates: [
      "phux-agent-rules",
      "phux-agent-session",
      "phux-beneath",
      "phux-chat",
      "phux-config",
      "phux-config-core",
      "phux-creator-kit",
      "phux-design",
      "phux-dial",
      "phux-frozen",
      "phux-git",
      "phux-perf",
      "phux-plugin",
      "phux-record",
      "phux-resource",
      "phux-screen",
      "phux-share",
      "phux-talk",
      "phux-terminal-api",
      "phux-tile",
      "phux-usage",
      "phux-vt",
      "phux-wire-fixtures",
      "phux-work",
    ],
  },
  {
    name: "runtimes",
    crates: [
      "phux-client",
      "phux-client-core",
      "phux-client-runtime",
      "phux-edge",
      "phux-old-server",
      "phux-server",
      "phux-terminal",
    ],
  },
  {
    name: "adapters",
    crates: ["phux-document", "phux-lua", "phux-mcp", "phux-page", "phux-pairing", "phux-window"],
  },
  { name: "composition", crates: ["phux"] },
];

const layerByCrate = new Map(
  LAYERS.flatMap(({ name, crates }, rank) =>
    crates.map((crate) => [crate, { name, rank }] as const),
  ),
);

interface Package {
  readonly name: string;
  readonly dependencies: readonly {
    // Cargo supplies the actual package name here, even for renamed imports.
    readonly name: string;
    readonly kind: "dev" | "build" | null;
    readonly target: string | null;
  }[];
}

export function crateLayerViolations(packages: readonly Package[]): string[] {
  const failures: string[] = [];
  for (const { name, dependencies } of packages) {
    const layer = layerByCrate.get(name);
    if (layer === undefined) {
      failures.push(`${name}: assign this workspace crate a layer`);
      continue;
    }
    for (const dependency of dependencies) {
      const target = layerByCrate.get(dependency.name);
      if (
        target === undefined &&
        dependency.name !== "phux" &&
        !dependency.name.startsWith("phux-")
      ) {
        continue;
      }
      const fixture = name === "phux-core" && dependency.name === "phux-frozen";
      if (dependency.kind === "dev" && (layer.rank > 0 || fixture)) continue;
      if (layer.rank > 0 && target !== undefined && target.rank <= layer.rank) continue;

      const declaration = [dependency.kind ?? "normal", dependency.target]
        .filter(Boolean)
        .join(", ");
      failures.push(
        `${name} (${layer.name}) cannot depend on ${dependency.name} (${target?.name ?? "outside the root layers"}) via a ${declaration} dependency`,
      );
    }
  }
  return failures.sort();
}

export function checkCrateLayers(): number {
  const { packages } = JSON.parse(
    capture(["cargo", "metadata", "--no-deps", "--offline", "--locked", "--format-version", "1"], {
      cwd: ROOT,
    }),
  ) as { packages: Package[] };
  return report(
    crateLayerViolations(packages),
    `crate layers hold across ${packages.length} workspace crates`,
  );
}
