"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-acp.py. Used with `"words": true` in fake.json; the words of fake_turns.py are others.

    run: <command>, patch: <file>, ask, slow: <seconds>, fail: <text>, compact, many: <n>, stay: <seconds>, say: <file>

Anything else is only answered. A turn that was not stopped, refused or failed ends with the answer
`echo: <instruction>`. `commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with these two tools: a refusal ends the turn; a question has something to
pick, so `ask` asks one; what is sent into an answer is answered behind it, in the same turn; `stay` is a subagent of
OpenCode and a schedule of Antigravity, not a process; Antigravity does not tell that it compacts by itself; the model
`refused` is refused when it is set and not when an instruction names it.
"""

import json
import os
import time
from types import SimpleNamespace

from fake_talk import Failed
from fake_turns import AntigravityTalk, OpenCodeTalk

SAY_CHUNK = 64 * 1024  # what `say:` sends at once
REFUSED = "이 모델을 쓸 수 없습니다"


def pieces(text, size):
    """`text` in parts of at most `size` bytes, none of which splits a character."""
    data = text.encode()
    start = 0
    while start < len(data):
        end = min(start + size, len(data))
        while end < len(data) and data[end] & 0xC0 == 0x80:
            end -= 1
        yield data[start:end].decode()
        start = end


def filled(text):
    return text.replace("$now", str(time.time_ns() // 1_000_000))


class Words:
    """Goes before a talk of fake_turns.py."""

    SIZE = 258000

    def size(self):
        return self.SIZE

    def full(self):
        return 120000

    def go_on(self, text):
        """After a tool: the echo says it."""

    def play(self, text):
        if text == "/compact":  # not a word: Devbox compacts with it
            return super().play(text)
        verb, colon, rest = text.partition(": ")
        if colon or text in ("ask", "compact"):
            word = getattr(self, f"word_{verb}", None)
            if word:
                word(rest)
        self.say(f"echo: {text}")

    def word_run(self, command):
        self.shell(filled(command))

    def word_patch(self, name):
        path, old = self.place(os.path.basename(name))
        more = "patched\n" if not old or old.endswith("\n") else "\npatched\n"
        # An edit names what it replaces: here the last line.
        last = old.splitlines(keepends=True)[-1] if old else None
        self.change(path, old, (old or "") + more, last and (last, last + more))

    def word_ask(self, _):
        self.on_ask()

    def word_slow(self, seconds):
        self.say(*["느림 "] * round(float(seconds) / 0.2), "", pause=0.2)

    def word_compact(self, _):
        """The tool makes room by itself, in the middle of a turn."""
        self.on_compact()

    def word_many(self, count):
        for number in range(1, int(count) + 1):
            said = f"행 {number}"
            if number % 2:
                self.short(f"echo {said}", said)
            else:
                self.say(said)

    def word_stay(self, seconds):
        self.on_stay(seconds)

    def word_say(self, name):
        said = json.loads(self.place(name)[1])
        self.message()
        for piece in pieces(filled(said["head"]), SAY_CHUNK):
            self.pause(0)
            self.chunk(piece)
        for piece in said["tail"]:
            self.pause(said["every"] / 1000)
            self.chunk(filled(piece))
        self.counted()


class OpenCodeWords(Words, OpenCodeTalk):
    QUESTION = ("색", "어느 색입니까?", {"빨강": "", "파랑": ""})

    def change(self, path, old, new, piece):
        name = os.path.basename(path)
        if piece:
            tool, given = "edit", {"path": name, "oldString": piece[0], "newString": piece[1]}
            said = f"Edited {name} (1 replacement)"
        else:
            tool, given = "write", {"path": name, "content": new}
            said = f"Created file successfully: {name}"
        call = self.tool(tool, "edit", tool, given, [path])
        diff = {"type": "diff", "path": path, "oldText": old, "newText": new}
        self.permit("edit", name, tool, call, title=name, content=[diff])
        with open(path, "w", encoding="utf-8") as file:
            file.write(new)
        self.done(call, {"truncated": False}, said)

    def short(self, command, printed):
        """A command that asks nothing and is over at once."""
        given = {"command": command, "cwd": self.folder}
        call = self.tool("shell", "execute", command, given, [self.folder], {"cwd": self.folder})
        self.done(call, {"status": "completed", "truncated": False, "exit": 0}, printed)

    def word_fail(self, text):
        raise Failed(-32603, f"Internal error: {text}", {"service": "session", "errorName": "provider.other"})


class AntigravityWords(Words, AntigravityTalk):
    QUESTION = ("색", ["빨강", "파랑"])

    def change(self, path, old, new, piece):
        if piece:
            tool, given = "edit_file", {"Path": path, "Replacement": piece[1], "Target": piece[0]}
            asked = {"type": "diff", "path": path, "newText": piece[1], "oldText": piece[0]}
        else:
            tool, given = "write_file", {"Path": path, "Content": new, "Overwrite": old is not None}
            asked = {"type": "diff", "path": path, "newText": new}
        call = self.tool(tool, "edit", f"File {os.path.basename(path)}", given, [path])
        if self.fake.folder.conversations()[self.id]["mode"] != "accept-edits":
            self.permit(call, content=[asked])
        with open(path, "w", encoding="utf-8") as file:
            file.write(new)
        diff = {"type": "diff", "path": path, "newText": new, **({} if old is None else {"oldText": old})}
        self.update("tool_call_update", **{**call, "status": "completed"}, rawOutput={}, content=[diff])

    def short(self, command, printed):
        given = {"CommandLine": command, "WaitMsBeforeAsync": 10000, "toolSummary": "fake"}
        call = self.tool("run_command", "execute", command, given)
        over = SimpleNamespace(code=0, printed=lambda: printed)
        self.update("tool_call_update", **{**call, **self.ran(over)})

    def word_fail(self, text):
        self.message()
        self.chunk(f"\n⚠ agent executor error: generating and executing: {text}\n")
        raise Failed


class Screen:
    """Goes before a tool of fake-acp.py: what the tool says of itself."""

    def __init__(self, folder, skips):
        super().__init__(folder, skips)
        given = self.script.get("commands")
        if given is not None:
            # OpenCode's adapter offers what stands behind `compact`.
            theirs = {command["name"]: command["description"] for command in given}
            self.COMMANDS = {"compact": self.COMMANDS["compact"], **theirs}

    def on_session_set_config_option(self, request, params):
        if params["configId"] == "model" and params["value"].split("/")[-1] == "refused":
            self.error(request, -32602, REFUSED)
        else:
            super().on_session_set_config_option(request, params)


SPEAKING = {OpenCodeTalk: (OpenCodeWords, "mock/refused"), AntigravityTalk: (AntigravityWords, "refused")}


def speaking(tool):
    """The tool of fake-acp.py with the words, and with a model that is refused."""
    talk, refused = SPEAKING[tool.Talk]
    models = {**tool.MODELS, refused: ("refused", ["low", "high"])}
    return type(tool.__name__, (Screen, tool), {"Talk": talk, "MODELS": models})
