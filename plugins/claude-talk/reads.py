"""Says what was said in a session of Claude Code, from the file that it keeps.

phux starts this while someone looks (`[[talks]]` in phux-plugin.toml) and
speaks the Agent Client Protocol with it. It only reads. Claude Code's file has
no promise about what is in it, so what this does not know it passes over, and
when the words themselves are not where they were it says so and shows nothing.
"""

import glob
import json
import os
import re
import select
import stat
import sys

LOOKS_EVERY = 0.3
# phux keeps the last 200 entries. With more it says that there is more.
LAST = 300
# phux cuts at 64 KiB and at 4 KiB, and marks what it cut.
MOST_TEXT = 70_000
MOST_OUTPUT = 8_000

UUID = re.compile(r"[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}")
REMINDER = re.compile(r"<system-reminder>.*?</system-reminder>", re.DOTALL)
COMMAND = re.compile(r"<command-name>(.*?)</command-name>", re.DOTALL)
ARGS = re.compile(r"<command-args>(.*?)</command-args>", re.DOTALL)
RAN = re.compile(r"\A<bash-input>(.*?)</bash-input>", re.DOTALL)
PRINTED = re.compile(r"</?bash-std(?:out|err)>")
# What says best what a tool was asked, the first that is there.
ASKED = ("command", "file_path", "notebook_path", "pattern", "url", "query", "description", "prompt")


class Unfit(Exception):
    """Why the conversation can't be read, for a person."""


class Line:
    """Where a line is, and what it hangs on. The words stay in the file."""

    __slots__ = ("at", "before", "message", "results", "shows", "tools", "uuid")

    def __init__(self, at, note, before):
        self.at = at
        self.uuid = note["uuid"]
        self.before = before
        self.shows = bool(updates(note))
        blocks = blocks_of(note)
        self.message = note["message"].get("id") if note["type"] == "assistant" else None
        self.tools = [b.get("id") for b in blocks if b.get("type") == "tool_use"]
        self.results = [b.get("tool_use_id") for b in blocks if b.get("type") == "tool_result"]


def blocks_of(note):
    """The parts of a message. A plain text is one."""
    if note["type"] not in ("user", "assistant"):
        return []
    message = note.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    if isinstance(content, str):
        return [{"type": "text", "text": content}]
    if not isinstance(content, list):
        raise Unfit("this version of Claude Code writes its sessions in another way")
    return [block for block in content if isinstance(block, dict)]


def is_from_person(note):
    origin = note.get("origin")
    kind = origin.get("kind") if isinstance(origin, dict) else "human"
    return kind == "human" and not note.get("isMeta") and not note.get("isCompactSummary")


def typed(text):
    """What a person typed, without what Claude Code put around it."""
    text = REMINDER.sub("", text).strip()
    if command := COMMAND.search(text):
        args = ARGS.search(text)
        return f"{command[1]} {args[1] if args else ''}".strip()
    if ran := RAN.search(text):
        return f"!{ran[1]}"
    if text.startswith("<bash-stdout>"):
        return PRINTED.sub("", text).strip()
    return "" if text.startswith("<local-command-") else text


def chunk(kind, name, text):
    content = {"type": "text", "text": text[:MOST_TEXT]}
    return {"sessionUpdate": kind, "messageId": name, "content": content}


def asked(block):
    given = block.get("input")
    if not isinstance(given, dict):
        return ""
    says = (given[key] for key in ASKED if isinstance(given.get(key), str))
    return next(says, "")[:2000]


def gave(content):
    if isinstance(content, str):
        return content
    parts = [part for part in content or [] if isinstance(part, dict)]
    texts = ["[image]" if part.get("type") == "image" else part.get("text", "") for part in parts]
    return "\n".join(text for text in texts if text)


def of_tool(block):
    text = gave(block.get("content"))[-MOST_OUTPUT:]
    return {
        "sessionUpdate": "tool_call_update",
        "toolCallId": block.get("tool_use_id"),
        "status": "failed" if block.get("is_error") else "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": text}}],
    }


def from_agent(name, block):
    kind = block.get("type")
    if kind == "text" and block["text"].strip():
        return chunk("agent_message_chunk", name, block["text"])
    if kind == "thinking" and block["thinking"].strip():
        return chunk("agent_thought_chunk", name, block["thinking"])
    if kind == "tool_use":
        call = {"sessionUpdate": "tool_call", "toolCallId": block["id"], "status": "in_progress"}
        return {**call, "name": block["name"], "title": asked(block)}
    return None


def from_user(name, block, is_person):
    kind = block.get("type")
    if kind == "tool_result":
        return of_tool(block)
    text = "[image]" if kind == "image" else typed(block.get("text") or "")
    return chunk("user_message_chunk", name, text) if is_person and text else None


def updates(note):
    """What a line says, as ACP has it."""
    if note["type"] == "attachment":
        # What a person typed while Claude worked.
        told = note.get("attachment") or {}
        if told.get("type") != "queued_command" or told.get("commandMode") != "prompt":
            return []
        if isinstance(told.get("prompt"), list):
            blocks = [block for block in told["prompt"] if isinstance(block, dict)]
        else:
            blocks = [{"type": "text", "text": told.get("prompt")}]
        said = [from_user(f"{note['uuid']}.{at}", b, is_from_person(told)) for at, b in enumerate(blocks)]
        return [one for one in said if one]
    is_agent, is_person = note["type"] == "assistant", is_from_person(note)
    said = []
    for at, block in enumerate(blocks_of(note)):
        name = f"{note['uuid']}.{at}"
        said.append(from_agent(name, block) if is_agent else from_user(name, block, is_person))
    return [one for one in said if one]


def opened(path):
    """Only a file of the user, at that very place: who names a session must not
    have phux read what is elsewhere."""
    file = os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb")
    had = os.fstat(file.fileno())
    is_there = os.path.realpath(path) == path
    if is_there and stat.S_ISREG(had.st_mode) and had.st_uid == os.getuid():
        return file
    file.close()
    raise Unfit("the file of this session is not a file of yours in Claude Code's folder")


class Session:
    """The file of a session, as far as it was read."""

    def __init__(self, path):
        self.file = opened(path)
        self.path = path
        self.end = 0
        self.lines = []
        self.known = {}
        self.title = None

    def is_same(self):
        """False when another file has its place, or it lost its end."""
        try:
            now, had = os.stat(self.path), os.fstat(self.file.fileno())
        except FileNotFoundError:
            return False
        return (now.st_dev, now.st_ino) == (had.st_dev, had.st_ino) and now.st_size >= self.end

    def reads(self):
        """Take in what is new. True when there was any."""
        had = self.end
        self.file.seek(had)
        for raw in self.file:
            if not raw.endswith(b"\n"):
                break
            self.takes(self.end, raw)
            self.end += len(raw)
        return self.end > had

    def takes(self, at, raw):
        # Most of a file is about other things, and some of that is large.
        if b'"uuid"' not in raw and b'-title"' not in raw[:40]:
            return
        try:
            note = json.loads(raw)
        except ValueError:
            return
        if not isinstance(note, dict):
            return
        if note.get("type") in ("custom-title", "ai-title"):
            self.takes_title(note)
        elif isinstance(note.get("uuid"), str) and not note.get("isSidechain"):
            self.takes_note(at, note)

    def takes_title(self, note):
        # The one that a person gave stays.
        if title := note.get("customTitle"):
            self.title = (True, title)
        elif (title := note.get("aiTitle")) and not (self.title and self.title[0]):
            self.title = (False, title)

    def takes_note(self, at, note):
        if note["uuid"] in self.known or not isinstance(note.get("type"), str):
            return
        before = self.known.get(note.get("parentUuid"))
        if note.get("subtype") == "compact_boundary":
            # It goes on from there, though Claude no longer has it in mind.
            before = self.known.get(note.get("logicalParentUuid"), len(self.lines) - 1)
        try:
            line = Line(at, note, before)
        except (AttributeError, KeyError, TypeError) as why:
            raise Unfit("this version of Claude Code writes its sessions in another way") from why
        self.known[note["uuid"]] = len(self.lines)
        self.lines.append(line)

    def conversation(self):
        """The lines that are shown, in order: those that lead to the last one.
        What a person went back from leads nowhere."""
        chain, at = set(), len(self.lines) - 1
        while at is not None and at >= 0 and at not in chain:
            chain.add(at)
            at = self.lines[at].before
        # Tools that ran at once hang beside each other, with what they gave.
        messages = {self.lines[at].message for at in chain} - {None}
        beside = {at for at, line in enumerate(self.lines) if line.message in messages}
        tools = {tool for at in chain | beside for tool in self.lines[at].tools}
        gave = {at for at, line in enumerate(self.lines) if not tools.isdisjoint(line.results)}
        return [at for at in sorted(chain | beside | gave) if self.lines[at].shows]

    def says(self, at):
        self.file.seek(self.lines[at].at)
        return updates(json.loads(self.file.readline()))


def file_of(session, cwd):
    """Its file, or None when nothing was said yet."""
    if not UUID.fullmatch(session):
        raise Unfit("this is no session of Claude Code")
    home = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.environ.get("HOME", ""), ".claude")
    projects = os.path.realpath(os.path.join(home, "projects"))
    found = glob.glob(os.path.join(glob.escape(projects), "*", f"{session}.jsonl"))
    if len(found) > 1:
        folder = re.sub(r"[^a-zA-Z0-9]", "-", cwd)
        found = [path for path in found if os.path.basename(os.path.dirname(path)) == folder]
        if not found:
            raise Unfit("Claude Code has two files of this session, and nobody can say which is right")
    return found[0] if found else None


class Agent:
    """The agent's side of ACP, as far as phux asks for it."""

    def __init__(self, out):
        self.out = out
        self.asked = None
        self.session = None
        self.told = []
        self.title = None

    def send(self, **message):
        self.out.write(json.dumps({"jsonrpc": "2.0", **message}, ensure_ascii=False).encode("utf-8", "replace") + b"\n")

    def update(self, update):
        self.send(method="session/update", params={"sessionId": self.asked[0], "update": update})

    def hears(self, line):
        message = json.loads(line)
        method, name = message.get("method"), message.get("id")
        if name is None:
            return
        if method == "initialize":
            self.send(id=name, result={"protocolVersion": 1, "agentCapabilities": {"loadSession": True}})
        elif method == "session/load":
            self.loads(name, message["params"])
        else:
            self.send(id=name, error={"code": -32601, "message": "Method not found"})

    def loads(self, name, params):
        self.asked = (params["sessionId"], params.get("cwd", ""))
        if self.session:
            self.session.file.close()
        self.session, self.told, self.title = None, [], None
        try:
            self.opens()
        except (Unfit, OSError) as why:
            says = str(why) if isinstance(why, Unfit) else "the file of this session can't be read"
            self.send(id=name, error={"code": -32603, "message": says})
            self.asked = None
            return
        self.send(id=name, result={})

    def opens(self):
        """Say all there is, once there is a file."""
        if path := file_of(*self.asked):
            self.session = Session(path)
            self.session.reads()
            self.tells(self.session.conversation()[-LAST:])

    def looks(self):
        """Say what is new."""
        if self.asked is None:
            return
        try:
            if self.session is None:
                self.opens()
            elif not self.session.is_same():
                self.changed()
            elif self.session.reads():
                self.goes_on(self.session.conversation())
        except (Unfit, OSError):
            # It is asked for again, and then this is said.
            self.changed()

    def goes_on(self, now):
        if not self.told:
            self.tells(now[-LAST:])
        elif set(self.told).issubset(now):
            last = self.told[-1]
            self.tells([at for at in now if at > last])
        else:
            self.changed()

    def tells(self, lines):
        for at in lines:
            for update in self.session.says(at):
                self.update(update)
        self.told += lines
        if self.session.title != self.title:
            self.title = self.session.title
            self.update({"sessionUpdate": "session_info_update", "title": str(self.title[1])})

    def changed(self):
        """It is another conversation now, as when a person went back in it."""
        self.asked = None
        self.send(method="_phux/session/changed")


def main():
    agent, had = Agent(sys.stdout.buffer), b""
    while True:
        ready, _, _ = select.select([0], [], [], LOOKS_EVERY)
        if ready:
            read = os.read(0, 65536)
            if not read:
                return
            *lines, had = (had + read).split(b"\n")
            for line in lines:
                agent.hears(line)
        else:
            agent.looks()
        agent.out.flush()


if __name__ == "__main__":
    try:
        main()
    except (BrokenPipeError, KeyboardInterrupt):
        os._exit(0)
