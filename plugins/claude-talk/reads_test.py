"""python3 reads_test.py: the reader on made-up sessions, with no phux or Claude."""
import io
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import reads  # noqa: E402

SESSION = "11111111-2222-3333-4444-555555555555"


def note(uuid, parent, kind="user", content="", **more):
    message = {"role": kind, "content": content}
    if kind == "assistant":
        message["id"] = more.pop("of", uuid)
    return {"type": kind, "uuid": uuid, "parentUuid": parent, "message": message, **more}


def use(uuid, parent, tool, of, command="ls"):
    call = {"type": "tool_use", "id": tool, "name": "Bash", "input": {"command": command}}
    return note(uuid, parent, "assistant", [call], of=of)


def result(uuid, parent, tool, text, **more):
    return note(uuid, parent, content=[{"type": "tool_result", "tool_use_id": tool, "content": text, **more}])


def text(words):
    return [{"type": "text", "text": words}]


class Case(unittest.TestCase):
    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.home = os.path.realpath(place.name)
        self.folder = os.path.join(self.home, ".claude", "projects", "-work")
        os.makedirs(self.folder)
        self.path = os.path.join(self.folder, f"{SESSION}.jsonl")
        self.had = dict(os.environ)
        self.addCleanup(lambda: (os.environ.clear(), os.environ.update(self.had)))
        os.environ["HOME"] = self.home
        os.environ.pop("CLAUDE_CONFIG_DIR", None)
        self.out = io.BytesIO()
        self.agent = reads.Agent(self.out)

    def write(self, *notes, end="\n"):
        with open(self.path, "a", encoding="utf-8") as file:
            file.write("\n".join(json.dumps(one) if isinstance(one, dict) else one for one in notes) + end)

    def said(self):
        lines = [json.loads(line) for line in self.out.getvalue().splitlines()]
        self.out.seek(0)
        self.out.truncate()
        return lines

    def ask(self, method, **params):
        self.agent.hears(json.dumps({"id": 1, "method": method, "params": params}))
        return self.said()

    def load(self, session=SESSION):
        return self.ask("session/load", sessionId=session, cwd="/work", mcpServers=[])

    def looks(self):
        self.agent.looks()
        return self.said()

    def words(self, lines):
        """What is said, in short, and that nothing else is."""
        short = []
        for line in lines:
            if "result" in line:
                short.append("loaded")
            elif "error" in line:
                short.append("no: " + line["error"]["message"])
            elif line["method"] != "session/update":
                short.append(line["method"])
            else:
                self.assertEqual(line["params"]["sessionId"], SESSION)
                short.append(self.short(line["params"]["update"]))
        return short

    @staticmethod
    def short(update):
        kind = update["sessionUpdate"]
        if kind == "tool_call":
            return f"{update['toolCallId']}: {update['name']} {update['title']}"
        if kind == "tool_call_update":
            return f"{update['toolCallId']} {update['status']}: {update['content'][0]['content']['text']}"
        if kind == "session_info_update":
            return f"title: {update['title']}"
        return f"{kind.split('_')[1] if kind.startswith('agent') else 'user'}: {update['content']['text']}"

    def test_a_conversation_is_said_and_goes_on(self):
        self.write(
            {"type": "a-kind-of-later", "uuid": 4, "x": []},
            "no json",
            "[]",
            {"type": "ai-title", "aiTitle": "Lists"},
            note("1", None, content="Hi<system-reminder>\nx</system-reminder>"),
            note("2", "1", "assistant", [{"type": "thinking", "thinking": "hm"}], of="m"),
            note("3", "2", "assistant", text("Hello"), of="m"),
            use("4", "3", "t1", "m"),
            result("5", "4", "t1", text("a\nb")),
            note("s", "5", "assistant", text("of a helper"), isSidechain=True),
        )
        self.write('{"type":"user","uuid":"6"', end="")
        said = ["user: Hi", "thought: hm", "message: Hello", "t1: Bash ls", "t1 completed: a\nb", "title: Lists"]
        self.assertEqual(self.words(self.load()), [*said, "loaded"])
        self.assertEqual(self.looks(), [])
        self.write(',"parentUuid":"5","message":{"content":"More"}}')
        self.assertEqual(self.words(self.looks()), ["user: More"])
        self.write({"type": "custom-title", "customTitle": "Mine"}, note("7", "6", "assistant", text("Yes")))
        self.assertEqual(self.words(self.looks()), ["message: Yes", "title: Mine"])

    def test_what_no_person_said_is_not_theirs(self):
        prompt = {"type": "queued_command", "commandMode": "prompt"}
        self.write(
            note("1", None, content="<command-name>/model</command-name> <command-args>opus</command-args>"),
            note("2", "1", content="<local-command-stdout>x</local-command-stdout>"),
            note("a", "2", content="<bash-input>ls</bash-input>"),
            note("b", "a", content="<bash-stdout>one\n</bash-stdout><bash-stderr></bash-stderr>"),
            note("3", "b", content="x", isMeta=True),
            note("4", "3", content="x", origin={"kind": "task-notification"}),
            {"type": "attachment", "uuid": "5", "parentUuid": "4", "attachment": {"type": "date", "prompt": "x"}},
            {"type": "attachment", "uuid": "6", "parentUuid": "5",
             "attachment": {**prompt, "prompt": "x", "isMeta": True, "origin": {"kind": "peer"}}},
            {"type": "attachment", "uuid": "7", "parentUuid": "6",
             "attachment": {**prompt, "prompt": "Also this", "origin": {"kind": "human"}}},
            note("8", "7", content=[{"type": "image", "source": {}}, *text("see")]),
        )
        self.assertEqual(self.words(self.load()),
                         ["user: /model opus", "user: !ls", "user: one", "user: Also this", "user: [image]", "user: see", "loaded"])

    def test_tools_that_ran_at_once_are_all_there(self):
        self.write(
            note("1", None, content="Go"),
            use("2", "1", "t1", "m", "one"),
            use("3", "2", "t2", "m", "two"),
            result("4", "2", "t1", "first"),
            use("5", "3", "t3", "m", "three"),
            result("6", "3", "t2", "second", is_error=True),
        )
        calls = ["user: Go", "t1: Bash one", "t2: Bash two", "t1 completed: first", "t3: Bash three", "t2 failed: second"]
        self.assertEqual(self.words(self.load()), [*calls, "loaded"])
        self.write(result("7", "5", "t3", "third"), note("8", "6", "assistant", text("Done")))
        self.assertEqual(self.words(self.looks()), ["t3 completed: third", "message: Done"])

    def test_what_someone_went_back_from_is_gone(self):
        self.write(note("1", None, content="A"), note("2", "1", "assistant", text("a")),
                   note("3", "2", content="B"), note("4", "3", "assistant", text("b")))
        self.load()
        self.write(note("5", "2", content="C"))
        self.assertEqual(self.words(self.looks()), ["_phux/session/changed"])
        self.assertEqual(self.looks(), [])
        self.assertEqual(self.words(self.load()), ["user: A", "message: a", "user: C", "loaded"])

    def test_before_a_compaction_is_shown_and_its_summary_is_not(self):
        cut = {"type": "system", "subtype": "compact_boundary", "parentUuid": None}
        self.write(
            note("1", None, content="A"), note("x", "1", content="gone"), note("2", "1", content="B"),
            {**cut, "uuid": "3", "logicalParentUuid": "2"},
            note("4", "3", content="summary", isCompactSummary=True),
            note("5", "4", content="C"),
            {**cut, "uuid": "6", "logicalParentUuid": "nowhere"},
            note("7", "6", content="D"),
        )
        self.assertEqual(self.words(self.load()), ["user: A", "user: B", "user: C", "user: D", "loaded"])

    def test_only_the_last_of_a_long_one_is_said(self):
        self.write(note("0", None, content="0"), *(note(str(at), str(at - 1), content=str(at)) for at in range(1, 1000)))
        said = self.words(self.load())
        self.assertEqual((said[0], said[-2], len(said)), ("user: 700", "user: 999", reads.LAST + 1))
        self.write(note("1000", "999", content="x" * 100_000), result("1001", "1000", "t", "é" * 100_000))
        sizes = [len(json.dumps(line, ensure_ascii=False).encode()) for line in self.looks()]
        self.assertTrue(all(5_000 < size < 75_000 for size in sizes), sizes)

    def test_a_session_begins_without_a_file(self):
        self.assertEqual(self.words(self.load()), ["loaded"])
        self.assertEqual(self.looks(), [])
        self.write(note("1", None, content="Hi"))
        self.assertEqual(self.words(self.looks()), ["user: Hi"])
        os.remove(self.path)
        self.write(note("1", None, content="Other"))
        self.assertEqual(self.words(self.looks()), ["_phux/session/changed"])

    def test_words_that_are_not_where_they_were_are_not_guessed(self):
        wrong = "no: this version of Claude Code writes its sessions in another way"
        for one in ({"type": "user", "uuid": "1", "parentUuid": None, "text": "Hi"},
                    note("1", None, "assistant", [{"type": "text", "words": "Hi"}]),
                    note("1", None, "assistant", [{"type": "tool_use", "id": "t"}])):
            with open(self.path, "w", encoding="utf-8"):
                pass
            self.write(one)
            self.assertEqual(self.words(self.load()), [wrong])
        os.remove(self.path)
        self.load()
        self.write(note("1", None, content="Hi"))
        self.looks()
        self.write({"type": "user", "uuid": "2", "parentUuid": "1"})
        self.assertEqual(self.words(self.looks()), ["_phux/session/changed"])
        self.assertEqual(self.words(self.load()), [wrong])

    def test_only_a_file_of_a_session_is_opened(self):
        secret = os.path.join(self.home, "secret.jsonl")
        with open(secret, "w", encoding="utf-8") as file:
            file.write(json.dumps(note("1", None, content="secret")) + "\n")
        for name in ("../../../secret", "*", "", SESSION + "/x", SESSION + "\n", "/etc/passwd"):
            self.assertEqual(self.words(self.load(name)), ["no: this is no session of Claude Code"])
        os.symlink(secret, self.path)
        self.assertEqual(self.words(self.load()), ["no: the file of this session can't be read"])
        os.remove(self.path)
        os.mkfifo(self.path)
        self.assertIn("not a file of yours", self.words(self.load())[0])
        os.remove(self.path)
        away = os.path.join(self.home, "away")
        os.mkdir(away)
        os.rename(secret, os.path.join(away, f"{SESSION}.jsonl"))
        os.symlink(away, os.path.join(self.home, ".claude", "projects", "-link"))
        self.assertIn("not a file of yours", self.words(self.load())[0])

    def test_of_two_files_the_one_of_the_folder_counts(self):
        self.write(note("1", None, content="Hi"))
        other = os.path.join(self.home, ".claude", "projects", "-else")
        os.mkdir(other)
        with open(os.path.join(other, f"{SESSION}.jsonl"), "w", encoding="utf-8"):
            pass
        self.assertEqual(self.words(self.load()), ["user: Hi", "loaded"])
        os.rename(self.folder, os.path.join(self.home, ".claude", "projects", "-third"))
        self.assertIn("two files", self.words(self.load())[0])

    def test_as_a_program(self):
        self.write(note("1", None, content="Hi"))
        reader = [sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "reads.py")]
        with subprocess.Popen(reader, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as runs:
            def says(**message):
                runs.stdin.write(json.dumps(message).encode() + b"\n")
                runs.stdin.flush()

            says(id=0, method="initialize", params={"protocolVersion": 1})
            first = json.loads(runs.stdout.readline())["result"]
            self.assertEqual(first, {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}})
            says(id="p", method="session/prompt", params={})
            self.assertEqual(json.loads(runs.stdout.readline())["error"]["code"], -32601)
            says(id=1, method="session/load", params={"sessionId": SESSION, "cwd": "/work"})
            self.assertEqual(self.words(json.loads(runs.stdout.readline()) for _ in range(2)), ["user: Hi", "loaded"])
            began = time.monotonic()
            self.write(note("2", "1", content="More"))
            self.assertEqual(self.words([json.loads(runs.stdout.readline())]), ["user: More"])
            self.assertLess(time.monotonic() - began, 5)
            runs.stdin.close()
            self.assertEqual(runs.wait(10), 0)


if __name__ == "__main__":
    unittest.main()
