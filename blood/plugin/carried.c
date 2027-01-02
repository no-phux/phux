/* What phux brings along: its own plugins and the starter settings, as they stand in the repository.
   Blood can not put a file into a program yet, and C can. tools/src/blood/carried-plugins.test.ts keeps the list whole. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define END , 0
static const uint8_t f0[] = {
#embed "../../distros/starter/README.md" suffix(END) if_empty(0)
};
static const uint8_t f1[] = {
#embed "../../distros/starter/starter.toml" suffix(END) if_empty(0)
};
static const uint8_t f2[] = {
#embed "../../plugins/agent-stats/README.md" suffix(END) if_empty(0)
};
static const uint8_t f3[] = {
#embed "../../plugins/agent-stats/native/mod.rs" suffix(END) if_empty(0)
};
static const uint8_t f4[] = {
#embed "../../plugins/agent-stats/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f5[] = {
#embed "../../plugins/agent-stats/scripts/publish.sh" suffix(END) if_empty(0)
};
static const uint8_t f6[] = {
#embed "../../plugins/agent-tools/README.md" suffix(END) if_empty(0)
};
static const uint8_t f7[] = {
#embed "../../plugins/agent-tools/config/phux/config.toml" suffix(END) if_empty(0)
};
static const uint8_t f8[] = {
#embed "../../plugins/agent-tools/integrations/amp.toml" suffix(END) if_empty(0)
};
static const uint8_t f9[] = {
#embed "../../plugins/agent-tools/integrations/claude-code.toml" suffix(END) if_empty(0)
};
static const uint8_t f10[] = {
#embed "../../plugins/agent-tools/integrations/codex.toml" suffix(END) if_empty(0)
};
static const uint8_t f11[] = {
#embed "../../plugins/agent-tools/integrations/cursor-agent.toml" suffix(END) if_empty(0)
};
static const uint8_t f12[] = {
#embed "../../plugins/agent-tools/integrations/gemini-cli.toml" suffix(END) if_empty(0)
};
static const uint8_t f13[] = {
#embed "../../plugins/agent-tools/integrations/generic-shell-agent.toml" suffix(END) if_empty(0)
};
static const uint8_t f14[] = {
#embed "../../plugins/agent-tools/integrations/goose.toml" suffix(END) if_empty(0)
};
static const uint8_t f15[] = {
#embed "../../plugins/agent-tools/integrations/grok.toml" suffix(END) if_empty(0)
};
static const uint8_t f16[] = {
#embed "../../plugins/agent-tools/integrations/omp.toml" suffix(END) if_empty(0)
};
static const uint8_t f17[] = {
#embed "../../plugins/agent-tools/integrations/opencode.toml" suffix(END) if_empty(0)
};
static const uint8_t f18[] = {
#embed "../../plugins/agent-tools/integrations/pi.toml" suffix(END) if_empty(0)
};
static const uint8_t f19[] = {
#embed "../../plugins/agent-tools/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f20[] = {
#embed "../../plugins/agent-tools/scripts/bench-common.sh" suffix(END) if_empty(0)
};
static const uint8_t f21[] = {
#embed "../../plugins/agent-tools/scripts/detect-agents.sh" suffix(END) if_empty(0)
};
static const uint8_t f22[] = {
#embed "../../plugins/agent-tools/scripts/drive-bench.sh" suffix(END) if_empty(0)
};
static const uint8_t f23[] = {
#embed "../../plugins/agent-tools/scripts/inspect.sh" suffix(END) if_empty(0)
};
static const uint8_t f24[] = {
#embed "../../plugins/agent-tools/scripts/integration-common.sh" suffix(END) if_empty(0)
};
static const uint8_t f25[] = {
#embed "../../plugins/agent-tools/scripts/launch-bench.sh" suffix(END) if_empty(0)
};
static const uint8_t f26[] = {
#embed "../../plugins/agent-tools/scripts/link-integration.sh" suffix(END) if_empty(0)
};
static const uint8_t f27[] = {
#embed "../../plugins/agent-tools/scripts/list-bench.sh" suffix(END) if_empty(0)
};
static const uint8_t f28[] = {
#embed "../../plugins/agent-tools/scripts/list-integrations.sh" suffix(END) if_empty(0)
};
static const uint8_t f29[] = {
#embed "../../plugins/agent-tools/scripts/phux-agent-wrap.sh" suffix(END) if_empty(0)
};
static const uint8_t f30[] = {
#embed "../../plugins/agent-tools/scripts/phux-grok-wrap.sh" suffix(END) if_empty(0)
};
static const uint8_t f31[] = {
#embed "../../plugins/agent-tools/scripts/smoke-agent-wrap.sh" suffix(END) if_empty(0)
};
static const uint8_t f32[] = {
#embed "../../plugins/agent-tools/scripts/smoke-integrations.sh" suffix(END) if_empty(0)
};
static const uint8_t f33[] = {
#embed "../../plugins/agent-tools/scripts/status-integrations.sh" suffix(END) if_empty(0)
};
static const uint8_t f34[] = {
#embed "../../plugins/agent-tools/scripts/unlink-integration.sh" suffix(END) if_empty(0)
};
static const uint8_t f35[] = {
#embed "../../plugins/agent-tools/scripts/validate-integrations.sh" suffix(END) if_empty(0)
};
static const uint8_t f36[] = {
#embed "../../plugins/browser/README.md" suffix(END) if_empty(0)
};
static const uint8_t f37[] = {
#embed "../../plugins/browser/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f38[] = {
#embed "../../plugins/continuum/README.md" suffix(END) if_empty(0)
};
static const uint8_t f39[] = {
#embed "../../plugins/continuum/config/phux/config.toml" suffix(END) if_empty(0)
};
static const uint8_t f40[] = {
#embed "../../plugins/continuum/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f41[] = {
#embed "../../plugins/continuum/scripts/autosave.sh" suffix(END) if_empty(0)
};
static const uint8_t f42[] = {
#embed "../../plugins/continuum/scripts/restore-latest.sh" suffix(END) if_empty(0)
};
static const uint8_t f43[] = {
#embed "../../plugins/host-stats/README.md" suffix(END) if_empty(0)
};
static const uint8_t f44[] = {
#embed "../../plugins/host-stats/native/mod.rs" suffix(END) if_empty(0)
};
static const uint8_t f45[] = {
#embed "../../plugins/host-stats/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f46[] = {
#embed "../../plugins/host-stats/scripts/run.sh" suffix(END) if_empty(0)
};
static const uint8_t f47[] = {
#embed "../../plugins/omarchy/README.md" suffix(END) if_empty(0)
};
static const uint8_t f48[] = {
#embed "../../plugins/omarchy/hypr/autostart.conf" suffix(END) if_empty(0)
};
static const uint8_t f49[] = {
#embed "../../plugins/omarchy/hypr/autostart.lua" suffix(END) if_empty(0)
};
static const uint8_t f50[] = {
#embed "../../plugins/omarchy/hypr/bindings.conf" suffix(END) if_empty(0)
};
static const uint8_t f51[] = {
#embed "../../plugins/omarchy/hypr/bindings.lua" suffix(END) if_empty(0)
};
static const uint8_t f52[] = {
#embed "../../plugins/omarchy/menu.rows" suffix(END) if_empty(0)
};
static const uint8_t f53[] = {
#embed "../../plugins/omarchy/omarchy.toml" suffix(END) if_empty(0)
};
static const uint8_t f54[] = {
#embed "../../plugins/omarchy/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f55[] = {
#embed "../../plugins/omarchy/scripts/omarchy.sh" suffix(END) if_empty(0)
};
static const uint8_t f56[] = {
#embed "../../plugins/omarchy/theme-hook" suffix(END) if_empty(0)
};
static const uint8_t f57[] = {
#embed "../../plugins/teleport/README.md" suffix(END) if_empty(0)
};
static const uint8_t f58[] = {
#embed "../../plugins/teleport/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f59[] = {
#embed "../../plugins/teleport/scripts/adapters.py" suffix(END) if_empty(0)
};
static const uint8_t f60[] = {
#embed "../../plugins/teleport/scripts/engine.py" suffix(END) if_empty(0)
};
static const uint8_t f61[] = {
#embed "../../plugins/teleport/scripts/hosts.py" suffix(END) if_empty(0)
};
static const uint8_t f62[] = {
#embed "../../plugins/teleport/scripts/run.sh" suffix(END) if_empty(0)
};
static const uint8_t f63[] = {
#embed "../../plugins/teleport/scripts/teleport.py" suffix(END) if_empty(0)
};
static const uint8_t f64[] = {
#embed "../../plugins/usage/README.md" suffix(END) if_empty(0)
};
static const uint8_t f65[] = {
#embed "../../plugins/usage/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f66[] = {
#embed "../../plugins/usage/scripts/publish.sh" suffix(END) if_empty(0)
};
static const uint8_t f67[] = {
#embed "../../plugins/usage/scripts/show.sh" suffix(END) if_empty(0)
};
static const uint8_t f68[] = {
#embed "../../plugins/mission/README.md" suffix(END) if_empty(0)
};
static const uint8_t f69[] = {
#embed "../../plugins/mission/phux-plugin.toml" suffix(END) if_empty(0)
};
static const uint8_t f70[] = {
#embed "../../plugins/opencode-talk/README.md" suffix(END) if_empty(0)
};
static const uint8_t f71[] = {
#embed "../../plugins/opencode-talk/phux-plugin.toml" suffix(END) if_empty(0)
};

static const struct { const char *name; const uint8_t *text; size_t size; } files[] = {
    {"distros/starter/README.md", f0, sizeof f0 - 1},
    {"distros/starter/starter.toml", f1, sizeof f1 - 1},
    {"plugins/agent-stats/README.md", f2, sizeof f2 - 1},
    {"plugins/agent-stats/native/mod.rs", f3, sizeof f3 - 1},
    {"plugins/agent-stats/phux-plugin.toml", f4, sizeof f4 - 1},
    {"plugins/agent-stats/scripts/publish.sh", f5, sizeof f5 - 1},
    {"plugins/agent-tools/README.md", f6, sizeof f6 - 1},
    {"plugins/agent-tools/config/phux/config.toml", f7, sizeof f7 - 1},
    {"plugins/agent-tools/integrations/amp.toml", f8, sizeof f8 - 1},
    {"plugins/agent-tools/integrations/claude-code.toml", f9, sizeof f9 - 1},
    {"plugins/agent-tools/integrations/codex.toml", f10, sizeof f10 - 1},
    {"plugins/agent-tools/integrations/cursor-agent.toml", f11, sizeof f11 - 1},
    {"plugins/agent-tools/integrations/gemini-cli.toml", f12, sizeof f12 - 1},
    {"plugins/agent-tools/integrations/generic-shell-agent.toml", f13, sizeof f13 - 1},
    {"plugins/agent-tools/integrations/goose.toml", f14, sizeof f14 - 1},
    {"plugins/agent-tools/integrations/grok.toml", f15, sizeof f15 - 1},
    {"plugins/agent-tools/integrations/omp.toml", f16, sizeof f16 - 1},
    {"plugins/agent-tools/integrations/opencode.toml", f17, sizeof f17 - 1},
    {"plugins/agent-tools/integrations/pi.toml", f18, sizeof f18 - 1},
    {"plugins/agent-tools/phux-plugin.toml", f19, sizeof f19 - 1},
    {"plugins/agent-tools/scripts/bench-common.sh", f20, sizeof f20 - 1},
    {"plugins/agent-tools/scripts/detect-agents.sh", f21, sizeof f21 - 1},
    {"plugins/agent-tools/scripts/drive-bench.sh", f22, sizeof f22 - 1},
    {"plugins/agent-tools/scripts/inspect.sh", f23, sizeof f23 - 1},
    {"plugins/agent-tools/scripts/integration-common.sh", f24, sizeof f24 - 1},
    {"plugins/agent-tools/scripts/launch-bench.sh", f25, sizeof f25 - 1},
    {"plugins/agent-tools/scripts/link-integration.sh", f26, sizeof f26 - 1},
    {"plugins/agent-tools/scripts/list-bench.sh", f27, sizeof f27 - 1},
    {"plugins/agent-tools/scripts/list-integrations.sh", f28, sizeof f28 - 1},
    {"plugins/agent-tools/scripts/phux-agent-wrap.sh", f29, sizeof f29 - 1},
    {"plugins/agent-tools/scripts/phux-grok-wrap.sh", f30, sizeof f30 - 1},
    {"plugins/agent-tools/scripts/smoke-agent-wrap.sh", f31, sizeof f31 - 1},
    {"plugins/agent-tools/scripts/smoke-integrations.sh", f32, sizeof f32 - 1},
    {"plugins/agent-tools/scripts/status-integrations.sh", f33, sizeof f33 - 1},
    {"plugins/agent-tools/scripts/unlink-integration.sh", f34, sizeof f34 - 1},
    {"plugins/agent-tools/scripts/validate-integrations.sh", f35, sizeof f35 - 1},
    {"plugins/browser/README.md", f36, sizeof f36 - 1},
    {"plugins/browser/phux-plugin.toml", f37, sizeof f37 - 1},
    {"plugins/continuum/README.md", f38, sizeof f38 - 1},
    {"plugins/continuum/config/phux/config.toml", f39, sizeof f39 - 1},
    {"plugins/continuum/phux-plugin.toml", f40, sizeof f40 - 1},
    {"plugins/continuum/scripts/autosave.sh", f41, sizeof f41 - 1},
    {"plugins/continuum/scripts/restore-latest.sh", f42, sizeof f42 - 1},
    {"plugins/host-stats/README.md", f43, sizeof f43 - 1},
    {"plugins/host-stats/native/mod.rs", f44, sizeof f44 - 1},
    {"plugins/host-stats/phux-plugin.toml", f45, sizeof f45 - 1},
    {"plugins/host-stats/scripts/run.sh", f46, sizeof f46 - 1},
    {"plugins/omarchy/README.md", f47, sizeof f47 - 1},
    {"plugins/omarchy/hypr/autostart.conf", f48, sizeof f48 - 1},
    {"plugins/omarchy/hypr/autostart.lua", f49, sizeof f49 - 1},
    {"plugins/omarchy/hypr/bindings.conf", f50, sizeof f50 - 1},
    {"plugins/omarchy/hypr/bindings.lua", f51, sizeof f51 - 1},
    {"plugins/omarchy/menu.rows", f52, sizeof f52 - 1},
    {"plugins/omarchy/omarchy.toml", f53, sizeof f53 - 1},
    {"plugins/omarchy/phux-plugin.toml", f54, sizeof f54 - 1},
    {"plugins/omarchy/scripts/omarchy.sh", f55, sizeof f55 - 1},
    {"plugins/omarchy/theme-hook", f56, sizeof f56 - 1},
    {"plugins/teleport/README.md", f57, sizeof f57 - 1},
    {"plugins/teleport/phux-plugin.toml", f58, sizeof f58 - 1},
    {"plugins/teleport/scripts/adapters.py", f59, sizeof f59 - 1},
    {"plugins/teleport/scripts/engine.py", f60, sizeof f60 - 1},
    {"plugins/teleport/scripts/hosts.py", f61, sizeof f61 - 1},
    {"plugins/teleport/scripts/run.sh", f62, sizeof f62 - 1},
    {"plugins/teleport/scripts/teleport.py", f63, sizeof f63 - 1},
    {"plugins/usage/README.md", f64, sizeof f64 - 1},
    {"plugins/usage/phux-plugin.toml", f65, sizeof f65 - 1},
    {"plugins/usage/scripts/publish.sh", f66, sizeof f66 - 1},
    {"plugins/usage/scripts/show.sh", f67, sizeof f67 - 1},
    {"plugins/mission/README.md", f68, sizeof f68 - 1},
    {"plugins/mission/phux-plugin.toml", f69, sizeof f69 - 1},
    {"plugins/opencode-talk/README.md", f70, sizeof f70 - 1},
    {"plugins/opencode-talk/phux-plugin.toml", f71, sizeof f71 - 1},
};

/* The name (0) or the text (1) of a file, if it fits in `to`, and how long it is. There is no file after the last. */
size_t phux_carried(uint32_t file, uint32_t part, uint8_t *to, size_t room) {
    if (file >= sizeof files / sizeof files[0]) return 0;
    const void *from = part ? (const void *)files[file].text : files[file].name;
    size_t size = part ? files[file].size : strlen(files[file].name);
    if (size <= room) memcpy(to, from, size);
    return size;
}
