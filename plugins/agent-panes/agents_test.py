"""python3 agents_test.py: the transcript parser and the drawings, with no phux or Claude."""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import agents  # noqa: E402

lines = [json.dumps(r) for r in [
    {"type": "api-request", "params": {"model": "protected.Claude-Sonnet-5"}, "timestamp": "2026-12-10T01:00:00Z"},
    {"type": "user", "message": {"content": "add a login page"}, "timestamp": "2026-12-10T01:00:01Z"},
    {"type": "assistant", "timestamp": "2026-12-10T01:00:05Z", "message": {
        "model": "claude-opus-5-5", "usage": {"input_tokens": 1200, "cache_read_input_tokens": 20000},
        "content": [{"type": "text", "text": "Looking at the app.\nmore"},
                    {"type": "tool_use", "name": "Bash", "input": {"command": "ls src"}}]}},
    {"type": "user", "timestamp": "2026-12-10T01:00:06Z", "message": {"content": [
        {"type": "tool_result", "is_error": True, "content": "no such dir"}]}},
    {"type": "assistant", "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "API Error: 503"}]}},
]] + ["not json", "[]"]
s = agents.parse(lines)
assert s["model"] == "claude-opus-5-5" and s["context"] == 21200, s
assert s["asked"] == "add a login page" and s["now"] == "Bash  ls src", s
assert [t for _, t, _ in s["log"]] == ["you: add a login page", "says: Looking at the app.", "Bash  ls src",
                                      "tool failed", "says: API Error: 503"], s["log"]
assert s["log"][-1][2] == agents.RED
assert agents.parse(lines[:2])["model"] == "protected.Claude-Sonnet-5"
assert agents.model_name("claude-opus-5-5") == "Opus 5.5"
assert agents.model_name("protected.Claude-Sonnet-4.5") == "Sonnet 4.5"
assert agents.model_name("claude-haiku-5-5-20261001") == "Haiku 5.5"

assert all(len(row) == 12 for frames in agents.CRABS.values() for art in frames for row in art)
entry = {"terminal": "@2", "session": "default", "state": "working", "attention": "normal",
         "agent": {"id": "claude-code"}, "cwd": "/home/student/project"}
frame = agents.sidecar_frame(entry, s, (["M  app.ts"], 3, 1))
assert frame[0][0].startswith(" Claude · working") and any("CHANGES  1 file  +3 −1" in t for t, _ in frame)
assert len(agents.pond_frame([entry, dict(entry, state="idle", attention="high")], 0)) == 6
assert agents.agent_style({"agent": {"id": "unknown"}}) is None
print("ok")
