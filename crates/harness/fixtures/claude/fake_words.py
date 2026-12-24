"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-claude.py. Used with `"words": true` in fake.json; the words of `Model.play` are others.

    run: <command>, patch: <file>, ask, slow: <seconds>, fail: <text>, compact, many: <n>, stay: <seconds>, say: <file>

Anything else is only answered. A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with Claude Code: every question has to be answered and has something to
pick, so `ask` asks one; what is sent into an answer comes after it as a turn of its own; the model `refused` is
refused when it is set and not when an instruction names it.
"""

import json
import os
import subprocess
import time

from fake_model import BY_RULE, BY_USER, Failed

SAY_CHUNK = 64 * 1024  # what `say:` sends at once
REFUSED = "이 모델을 쓸 수 없습니다"
COLOUR = {"question": "색", "header": "색", "multiSelect": False,
          "options": [{"label": "빨강", "description": ""}, {"label": "파랑", "description": ""}]}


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
    """Goes before `Fake`, and leaves everything to it without `"words": true`."""

    @property
    def words(self):
        return self.script.get("words") is True

    def log(self, **entry):
        # One record holds what several conversations were given.
        super().log(**({"folder": os.getcwd()} if self.words else {}), **entry)

    def on_initialize(self, asked):
        answer = super().on_initialize(asked)
        if "commands" in self.script:
            answer["response"]["commands"] = self.script["commands"]
        return answer

    def on_get_context_usage(self, asked):
        if not self.words:
            return super().on_get_context_usage(asked)
        return {"response": {"totalTokens": 120000, "maxTokens": 258000}}

    def on_set_model(self, asked):
        if self.words and asked["model"] == "refused":
            return {"subtype": "error", "error": REFUSED}
        return super().on_set_model(asked)

    def shrink(self, turn, trigger, seconds=0):
        super().shrink(turn, trigger, 0.3 if self.words else seconds)

    def play(self, turn, text):
        if not self.words:
            return super().play(turn, text)
        verb, colon, rest = text.partition(": ")
        if colon or text in ("ask", "compact"):
            word = getattr(self, f"word_{verb}", None)
            if word:
                word(turn, rest)
        self.answer(turn, f"echo: {text}")

    def answer(self, turn, text):
        self.message(turn, {"type": "text"}, [text])

    def word_run(self, turn, command):
        given = {"command": filled(command), "description": "test command"}
        self.execute(turn, self.call(turn, "Bash", given), given)
        self.absorb(turn)

    def word_patch(self, turn, name):
        path = os.path.join(os.getcwd(), os.path.basename(name))
        held = None
        if os.path.exists(path):
            with open(path, encoding="utf-8") as file:
                held = file.read()
        if held is None:
            tool, given = "Write", {"file_path": path, "content": "patched\n"}
            told = {"type": "create", "filePath": path, "content": "patched\n", "structuredPatch": [],
                    "originalFile": None}
        else:
            last = (held.splitlines(keepends=True) or [""])[-1]
            lines = len(held.splitlines())
            tool = "Edit"
            given = {"file_path": path, "old_string": last, "new_string": f"{last}patched\n", "replace_all": False}
            hunk = {"oldStart": lines, "oldLines": 1, "newStart": lines, "newLines": 2,
                    "lines": [f" {last.rstrip()}", "+patched"]}
            told = {"filePath": path, "originalFile": held, "structuredPatch": [hunk]}
        call = self.call(turn, tool, given)
        wider = {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
        if self.ask(turn, call, tool, given, description=os.path.basename(path), permission_suggestions=[wider]):
            with open(path, "a", encoding="utf-8") as file:
                file.write("patched\n")
            self.done(call, f"The file {path} has been updated successfully.", told, permission_decision=BY_USER)
        self.absorb(turn)

    def word_ask(self, turn, _):
        given = {"questions": [COLOUR]}
        call = self.call(turn, "AskUserQuestion", given)
        answer = self.ask(turn, call, "AskUserQuestion", given, requires_user_interaction=True)
        if answer:
            self.done(call, "The user answered.", answer["updatedInput"], permission_decision=BY_USER)

    def word_slow(self, turn, seconds):
        self.message(turn, {"type": "text"}, ["느림 "] * round(float(seconds) / 0.2), 0.2)

    def word_fail(self, turn, words):
        self.system("status", status="requesting", **turn.ours("user_message_uuids"))
        raise Failed(None, words)

    def word_compact(self, turn, _):
        """The tool makes room by itself, in the middle of a turn."""
        self.shrink(turn, "auto")

    def word_many(self, turn, count):
        for number in range(1, int(count) + 1):
            said = f"행 {number}"
            if number % 2:
                call = self.call(turn, "Bash", {"command": f"echo {said}", "description": "test command"})
                told = {"stdout": said, "stderr": "", "interrupted": False}
                self.done(call, said, told, permission_decision=BY_RULE)
            else:
                self.answer(turn, said)

    def word_stay(self, turn, seconds):
        """A command that goes on after its turn, without an approval."""
        command = f"sleep {float(seconds):g}"
        given = {"command": command, "description": "test command", "run_in_background": True}
        call = self.call(turn, "Bash", given)
        process = self.start(command, subprocess.DEVNULL)
        self.log(spawned=process.pid)
        self.detach(call, process, BY_RULE)

    def word_say(self, turn, name):
        with open(os.path.join(os.getcwd(), name), encoding="utf-8") as file:
            said = json.load(file)

        def parts():
            yield from pieces(filled(said["head"]), SAY_CHUNK)
            for piece in said["tail"]:
                with self.changed:
                    self.changed.wait_for(lambda: turn.stopped, said["every"] / 1000)
                yield filled(piece)

        self.message(turn, {"type": "text"}, parts())
