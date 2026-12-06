"""Real CLI/package lifecycle assertions; no simulated native acceptance."""
import json
from pathlib import Path
from external_platform_support import until

PICKER = "com.phux.example.external-picker"
SIDECAR = "com.phux.example.agent-sidecar"


def row(private, plugin_id):
    rows = private.json("plugin", "list", "--json")["plugins"]
    return next(item for item in rows if item["id"] == plugin_id)


def install_and_toggle(private):
    private.install()
    for plugin_id in (PICKER, SIDECAR):
        installed = row(private, plugin_id)
        root = Path(installed["plugin_root"])
        assert root.is_dir() and root not in private.sources.values(), installed
        private.run("plugin", "disable", plugin_id, "--json")
        assert row(private, plugin_id)["enabled"] is False
        private.run("plugin", "enable", plugin_id, "--json")
        assert row(private, plugin_id)["enabled"] is True


def headless_scope(private):
    for plugin_id, action in ((PICKER, "file"), (SIDECAR, "context")):
        result = private.run("config", "run", plugin_id, action, "--json", "--timeout", "3",
                             "--target-json", '{"resource_handle":"@999","transport":"uds"}', success=False)
        combined = result.stdout + result.stderr
        assert "unsupported" in combined.lower(), combined
        # Legacy raw captured child control output is not a stdio adapter.
        assert '"type":"request"' not in result.stdout, result.stdout
        assert '"type": "request"' not in result.stdout, result.stdout
        try:
            json.loads(result.stdout or result.stderr)
        except json.JSONDecodeError as error:
            raise AssertionError("headless --json must expose structured unsupported/refused, not plain stderr: " + combined) from error


def update_retains_state(private):
    # Seed the normative state location. This tests package publication retention;
    # the real-client driver separately verifies actual runtime state injection.
    state = private.expected_state(PICKER)
    state.mkdir(mode=0o700, parents=True, exist_ok=True)
    marker = state / "operator-preferences.json"
    marker.write_text('{"filter":"durable","selected":7}')
    before = row(private, PICKER)
    source = private.sources["external-picker"] / "phux-plugin.toml"
    source.write_text(source.read_text().replace('version = "0.1.0"', 'version = "0.1.1"'))
    private.run("plugin", "update", PICKER, "--json")
    after = row(private, PICKER)
    assert after["version"] == "0.1.1", after
    assert marker.read_text() == '{"filter":"durable","selected":7}'
    # A rejected replacement must not erase the current package or persistent data.
    valid = source.read_text()
    source.write_text("invalid = [\n")
    private.run("plugin", "update", PICKER, "--json", success=False)
    assert row(private, PICKER)["plugin_root"] == after["plugin_root"]
    source.write_text(valid)
    assert marker.read_text() == '{"filter":"durable","selected":7}'
    (private.output / "update.json").write_text(json.dumps({"before": before["plugin_root"],
        "after": after["plugin_root"], "version_updated": True, "state_retained": True,
        "malformed_replacement_refused": True}, indent=2))
    assert after["plugin_root"] != before["plugin_root"], "updates must publish a new immutable revision"
    assert Path(before["plugin_root"]).is_dir(), "running old revisions must remain intact"
    return marker


def exact_restore(private, marker):
    # This intentionally fails on a binary without the restore adapter. No skip
    # or fetching latest can turn an unimplemented contract into a passing gate.
    private.run("plugin", "restore", "--json")
    assert row(private, PICKER)["version"] == "0.1.1"
    assert marker.read_text() == '{"filter":"durable","selected":7}'
    source = private.sources["external-picker"] / "phux-plugin.toml"
    source.write_text(source.read_text().replace('version = "0.1.1"', 'version = "9.0.0"'))
    private.run("plugin", "restore", "--json")
    assert row(private, PICKER)["version"] == "0.1.1", "restore must not advance to latest source"


def worker_record(private):
    paths = list(Path(private.env["XDG_STATE_HOME"]).rglob("worker.json"))
    if len(paths) != 1:
        return {}
    return json.loads(paths[0].read_text())


def supervised_lifecycle(private):
    with private.server():
        running = until(lambda: worker_record(private), lambda value: value.get("status") == "running",
                        "supervised worker started")
        private.run("config", "reload")
        private.run("plugin", "disable", SIDECAR, "--json")
        until(lambda: worker_record(private), lambda value: value.get("status") == "stopped",
              "disable observes graceful worker retirement")
        private.run("plugin", "enable", SIDECAR, "--json")
        until(lambda: worker_record(private),
              lambda value: value.get("status") == "running" and value.get("pid") != running["pid"],
              "re-enable starts a new supervised worker")
        private.run("plugin", "log", "--startup", "worker")
    until(lambda: worker_record(private), lambda value: value.get("status") == "stopped",
          "private server shutdown retires worker")


def run(private, basic=False):
    install_and_toggle(private)
    if basic:
        return
    marker = private.expected_state(PICKER) / "operator-preferences.json"
    checks = [("headless scope", lambda: headless_scope(private)),
              ("update and state", lambda: update_retains_state(private)),
              ("supervised lifecycle", lambda: supervised_lifecycle(private)),
              ("exact restore", lambda: exact_restore(private, marker))]
    results = []
    for name, check in checks:
        try:
            check()
            results.append({"check": name, "passed": True})
        except Exception as error:
            results.append({"check": name, "passed": False, "error": str(error)})
    (private.output / "lifecycle.json").write_text(json.dumps(results, indent=2))
    failures = [result for result in results if not result["passed"]]
    assert not failures, failures
