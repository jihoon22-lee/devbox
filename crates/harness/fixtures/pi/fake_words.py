"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-pi.py. Used with `"words": true` in fake.json; the words of `Fake.act` are others.

    run: <command>, patch: <file>, ask, slow: <seconds>, fail: <text>, compact, many: <n>, stay: <seconds>, say: <file>

Anything else is only answered. A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with Pi: it asks for no approval, so before `run` and `patch` an extension
asks whether to go on, as the recorded one does (`dialogs.jsonl`); `ask` is one dialog of an extension; nothing tells
of what `stay` leaves; the model `refused` is refused when it is set and not when an instruction names it.
"""

import json
import os
import subprocess
import time

SAY_CHUNK = 64 * 1024  # what `say:` sends at once
REFUSED = "이 모델을 쓸 수 없습니다"
CONTEXT = {"tokens": 120000, "contextWindow": 258000, "percent": 46.5}


class Aborted(Exception):
    """The run was stopped. With an argument the lines have said so already."""


def block(text):
    return [{"type": "text", "text": text}]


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


def placed(script, entry):
    """What is written down of a line: with the words one record holds what several conversations were given."""
    return {"folder": os.getcwd(), **entry} if script.get("words") is True else entry


class Words:
    """Goes before `Fake`, and leaves everything to it without `"words": true`."""

    # The commands that `stay` left. They end with the tool.
    left = ()

    @property
    def words(self):
        return self.script.get("words") is True

    def commands(self):
        given = self.script.get("commands")
        if given is None:
            return super().commands()
        source = {"path": "fake", "source": "local", "scope": "user", "origin": "top-level"}
        return [{**command, "source": "prompt", "sourceInfo": source} for command in given]

    def stats(self):
        return {**super().stats(), **({"contextUsage": CONTEXT} if self.words else {})}

    def set_model(self, asked):
        if self.words and asked.get("modelId") == "refused":
            return self.response(asked, error=REFUSED)
        return super().set_model(asked)

    def close(self):
        super().close()
        for command in self.left:
            command.kill()
            command.wait()

    def act(self, text):
        if not self.words:
            return super().act(text)
        verb, colon, rest = text.partition(": ")
        word = getattr(self, f"word_{verb}", None) if colon or text in ("ask", "compact") else None
        # A word that ends the run says so.
        if not (word and word(rest)):
            self.say(f"echo: {text}")

    def tell(self, parts):
        """An answer in parts, each after so many seconds. A stop cuts it, and the run with it."""
        content = block("")
        cut = {}

        def stream():
            self.piece(type="text_start", contentIndex=0)
            for part, pause in parts:
                if self.aborted.wait(pause):
                    cut.update(stopReason="aborted", errorMessage="Request was aborted")
                    break
                part = filled(part)
                content[0]["text"] += part
                self.piece(type="text_delta", contentIndex=0, delta=part)
            self.piece(type="text_end", contentIndex=0, content=content[0]["text"])
            return cut

        self.assistant(content, "stop", stream)
        if cut:
            raise Aborted("told")
        self.turn_end("stop")
        self.event("turn_start")

    def gated(self, about, work):
        """`work` once the user has let the extension go on."""
        def asked(call):
            to = self.dialog("confirm", title="Extension gate", message=about)
            if self.answers[to].get().get("confirmed") is True:
                return work(call)
            return {"content": block("blocked by extension"), "details": {}}, True

        return asked

    def word_run(self, command):
        command = filled(command)
        self.tool("bash", {"command": command}, self.gated(command, self.running_of(command)))

    def word_patch(self, name):
        name = os.path.basename(name)
        text = "patched\n"
        if os.path.exists(name):
            with open(name, encoding="utf-8") as file:
                text = file.read() + text

        def work(_call):
            with open(name, "w", encoding="utf-8") as file:
                file.write(text)
            return {"content": block(f"Successfully wrote to {name}"), "details": {}}, False

        self.tool("write", {"path": name, "content": text}, self.gated(name, work))

    def word_ask(self, _):
        self.answers[self.dialog("select", title="색", options=["빨강", "파랑"])].get()
        if self.aborted.is_set():
            raise Aborted

    def word_slow(self, seconds):
        self.tell([("느림 ", 0.2)] * round(float(seconds) / 0.2))

    def word_fail(self, text):
        self.assistant([], "error", errorMessage=text)
        self.turn_end("error")
        return True

    def word_compact(self, _):
        """The tool makes room by itself, in the middle of a turn."""
        self.event("compaction_start", reason="threshold")
        if self.aborted.wait(0.3):
            self.event("compaction_end", reason="threshold", aborted=True, willRetry=False)
            raise Aborted
        result = {"summary": "summary", "firstKeptEntryId": "1", "tokensBefore": 120000, "estimatedTokensAfter": 100}
        self.event("compaction_end", reason="threshold", result=result, aborted=False, willRetry=False)

    def word_many(self, count):
        for number in range(1, int(count) + 1):
            said = f"행 {number}"
            if number % 2:
                self.printed(f"echo {said}", said)
            else:
                self.tell([(said, 0)])

    def word_stay(self, seconds):
        """A command that outlives its call, as a shell leaves one behind `&`."""
        command = f"sleep {float(seconds):g}"
        process = subprocess.Popen(["bash", "-c", command], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, start_new_session=True)
        self.left = [*self.left, process]
        self.keep({"spawned": process.pid})
        self.printed(f"{command} &", "")

    def printed(self, command, output):
        """A command that asks nothing and is over at once."""
        said = {"output": output, "truncated": False, "exit_code": 0}
        result = {"content": block(output), "structuredContent": said, "details": {}}
        self.tool("bash", {"command": command}, lambda _call: (result, False))

    def word_say(self, name):
        with open(name, encoding="utf-8") as file:
            said = json.load(file)
        head = [(piece, 0) for piece in pieces(filled(said["head"]), SAY_CHUNK)]
        self.tell(head + [(piece, said["every"] / 1000) for piece in said["tail"]])
