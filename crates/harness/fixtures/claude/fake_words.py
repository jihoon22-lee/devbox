"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-claude.py. Used with `"words": true` in fake.json; the words of `Model.play` are others.

    run: <command>, patch: <file>, edit: <file>, images, ask, slow: <seconds>, fail: <text>, compact,
    many: <n>, stay: <seconds>, say: <file>

`edit` adds a line without asking, `images` tells of the pictures of the instruction. Anything else is only answered.
A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with Claude Code: every question has to be answered and has something to
pick, so `ask` asks one; what is sent into an answer comes after it as a turn of its own; the model `refused` is
refused when it is set and not when an instruction names it.

`Kept` is there without the words: a conversation of `past` in fake.json, one process at a time, and the terminal.
"""

import base64
import fcntl
import hashlib
import json
import os
import subprocess
import sys
import time

from fake_model import BY_RULE, BY_USER, Failed, Stopped, new_id

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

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


def pictures(content):
    """The bytes of each picture among the parts of an instruction."""
    return [base64.b64decode(part["source"]["data"]) for part in content if part["type"] == "image"]


class Kept:
    """The history of a conversation, whoever writes it."""

    def begin(self):
        """Whether the conversation is there. A past one of this folder is once it is asked for by its ID: it is in
        no list."""
        if os.path.exists(self.history):
            return True
        for talk in self.script.get("past", []):
            if "--resume" in self.given and (talk["id"], talk["folder"]) == (self.session, os.getcwd()):
                for item in talk["items"]:
                    self.heard("user" if "user" in item else "assistant", item.get("user", item.get("answer", "")))
                return True
        return False

    def heard(self, role, text):
        self.keep(role, new_id(), message={"role": role, "content": [{"type": "text", "text": text}]})

    def hold(self):
        """Keeps the conversation while this process runs. One that another has open is opened all the same, as the
        tool does, and `overlap.log` says so."""
        os.makedirs(os.path.join(self.home, "fake-held"), exist_ok=True)
        self.held = open(os.path.join(self.home, "fake-held", self.session), "w")
        try:
            fcntl.flock(self.held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            with open(os.path.join(self.home, "overlap.log"), "a", encoding="utf-8") as file:
                file.write(json.dumps({"id": self.session, "argv": sys.argv}) + "\n")

    def terminal(self):
        """The program of the user: every line is answered once, until `exit` or the end of the input."""
        self.log(terminal=sys.argv[1:])
        if not self.begin():
            return f"No conversation found with session ID: {self.session}"
        self.hold()
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.log(typed=line)
            if line == "exit":
                break
            self.heard("user", line)
            self.heard("assistant", f"echo: {line}")
            print(f"echo: {line}", flush=True)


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
        if verb in asker.WORDS and (colon or text == "tools"):
            return self.asked_word(turn, verb, rest)
        if colon or text in ("ask", "compact", "images"):
            word = getattr(self, f"word_{verb}", None)
            if word:
                word(turn, rest)
        self.answer(turn, f"echo: {text}")

    def asked_word(self, turn, verb, rest):
        """A word of `asker.py`: its answer is the answer of the turn."""
        call = None
        # The separate ping fixture has no permission protocol. A real
        # delegation call asks by default, including in plan mode.
        names = ("list_targets", "start_child", "child_status", "send_child", "stop_child")
        if verb == "call" and self.delegate and rest.partition(" ")[0] in names:
            name, _, arguments = rest.partition(" ")
            tool, given = f"mcp__{self.delegate}__{name}", json.loads(arguments or "{}")
            call = self.call(turn, tool, given)
            allowed = self.given.get("--allowedTools") in (tool, f"mcp__{self.delegate}")
            if self.mode != "bypassPermissions" and (not allowed or self.mode == "plan"):
                info = {"name": self.delegate, "source": "dynamic"}
                answer = self.ask(turn, call, tool, given, mcp_server=info)
                if not answer or answer.get("updatedInput") != given:
                    return self.answer(turn, "결과: 없음")
        work = asker.Work(self.asker, verb, rest, ready=self.script.get("turnReady"))
        while not work.done.is_set():
            with self.changed:
                if self.changed.wait_for(lambda: turn.stopped, 0.02):
                    work.cancel()
                    raise Stopped("aborted_tools")
        if call:
            self.done(call, work.text, {"content": work.text})
        self.answer(turn, work.text)

    def answer(self, turn, text):
        self.message(turn, {"type": "text"}, [text])

    def word_run(self, turn, command):
        given = {"command": filled(command), "description": "test command"}
        self.execute(turn, self.call(turn, "Bash", given), given)
        self.absorb(turn)

    def word_images(self, turn, _):
        told = [f"그림 {number}: {len(data)} {hashlib.sha256(data).hexdigest()[:12]}"
                for number, data in enumerate(turn.given["pictures"], 1)]
        self.answer(turn, "\n".join(told) or "그림 없음")

    def changed_file(self, path, line):
        """One more line at the end of a file: the tool, what it is given and what it tells, and what it adds."""
        held = None
        if os.path.exists(path):
            with open(path, encoding="utf-8") as file:
                held = file.read()
        if held is None:
            line += "\n"
            told = {"type": "create", "filePath": path, "content": line, "structuredPatch": [], "originalFile": None}
            return "Write", {"file_path": path, "content": line}, told, line
        last = (held.splitlines(keepends=True) or [""])[-1]
        lines = len(held.splitlines())
        more = ("\n" if last and not last.endswith("\n") else "") + line + "\n"
        given = {"file_path": path, "old_string": last, "new_string": last + more, "replace_all": False}
        hunk = {"oldStart": lines, "oldLines": 1, "newStart": lines, "newLines": 2,
                "lines": [f" {last.rstrip()}", f"+{line}"]}
        return "Edit", given, {"filePath": path, "originalFile": held, "structuredPatch": [hunk]}, more

    def write_more(self, call, path, more, told, by):
        with open(path, "a", encoding="utf-8") as file:
            file.write(more)
        self.done(call, f"The file {path} has been updated successfully.", told, permission_decision=by)

    def word_patch(self, turn, name):
        path = os.path.join(os.getcwd(), os.path.basename(name))
        tool, given, told, more = self.changed_file(path, "patched")
        call = self.call(turn, tool, given)
        wider = {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
        if self.ask(turn, call, tool, given, description=os.path.basename(path), permission_suggestions=[wider]):
            self.write_more(call, path, more, told, BY_USER)
        self.absorb(turn)

    def word_edit(self, turn, name):
        """As after a rule that allows it."""
        path = os.path.join(os.getcwd(), name)
        tool, given, told, more = self.changed_file(path, "edited")
        self.write_more(self.call(turn, tool, given), path, more, told, BY_RULE)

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
