"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-omp.py. Used with `"words": true` in fake.json; the words of `Fake.act` are others.

    run: <command>, patch: <file>, ask, slow: <seconds>, fail: <text>, compact, many: <n>, stay: <seconds>, say: <file>

Anything else is only answered. A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own: `jobs`, by which a command in
the background is ended, is the tool's own there too.
What is not as with the other fakes is so with omp: a form can be sent off without an answer, and refusing it ends the
turn; `patch` writes the whole file anew; the model `refused` is refused when it is set and not when an instruction
names it.
"""

import json
import os
import time

from fake_omp_tools import Aborted, block

SAY_CHUNK = 64 * 1024  # what `say:` sends at once
REFUSED = "이 모델을 쓸 수 없습니다"
CONTEXT = {"tokens": 120000, "contextWindow": 258000, "percent": 46.5}
FORM = (
    '<form><fieldset><legend>색</legend>'
    '<label><input type="radio" name="q1" value="빨강"> 빨강</label>'
    '<label><input type="radio" name="q1" value="파랑"> 파랑</label></fieldset>'
    '<label>이유 <input type="text" name="q2"></label></form>')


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

    # Commands that ask nothing, as those the user has allowed for the conversation.
    unasked = False

    @property
    def words(self):
        return self.script.get("words") is True

    def commands(self):
        given = self.script.get("commands")
        if given is None:
            return super().commands()
        return [{**command, "source": "builtin" if command["name"] == "jobs" else "file"} for command in given]

    def context(self):
        return CONTEXT if self.words else super().context()

    def form(self):
        return FORM if self.words else super().form()

    def set_model(self, asked):
        if self.words and asked.get("modelId") == "refused":
            return self.response(asked, error=REFUSED)
        return super().set_model(asked)

    def status(self, code):
        if not self.words:
            return super().status(code)
        return {**({"exitCode": code} if code else {}), "trace": {"status": code}}

    def allowed(self, name, call, title):
        return self.unasked or super().allowed(name, call, title)

    def act(self, text):
        if not self.words:
            return super().act(text)
        verb, colon, rest = text.partition(": ")
        word = getattr(self, f"word_{verb}", None) if colon or text in ("ask", "compact") else None
        error = word(rest) if word else None
        if not error:
            self.say(f"echo: {text}")
        return error

    def tell(self, parts):
        """An answer in parts, each after so many seconds. A stop cuts it, and the run with it."""
        content = block("")
        cut = {}

        def stream():
            self.piece("text_start", contentIndex=0)
            for part, pause in parts:
                with self.changed:
                    if self.changed.wait_for(lambda: self.aborted, pause):
                        cut.update(stopReason="aborted", errorMessage="Interrupted by user")
                        return cut
                part = filled(part)
                content[0]["text"] += part
                self.piece("text_delta", contentIndex=0, delta=part)
            self.piece("text_end", contentIndex=0, content=content[0]["text"])

        self.assistant(content, "stop", stream)
        if cut:
            raise Aborted("told")
        self.turn_end("stop")
        self.event("turn_start")

    def word_run(self, command):
        self.shell(filled(command))

    def word_patch(self, name):
        name = os.path.basename(name)
        text = "patched\n"
        if os.path.exists(name):
            with open(name, encoding="utf-8") as file:
                text = file.read() + text
        self.patch(name, text)

    def word_ask(self, _):
        self.ask()

    def word_slow(self, seconds):
        self.tell([("느림 ", 0.2)] * round(float(seconds) / 0.2))

    def word_fail(self, text):
        self.assistant([], "error", errorMessage=text)
        self.turn_end("error")
        return {"message": text, "provider": "mock", "model": "mock-a", "retryable": False}

    def word_compact(self, _):
        """The tool makes room by itself, in the middle of a turn."""
        self.event("auto_compaction_start", reason="threshold", action="context-full")
        with self.changed:
            aborted = self.changed.wait_for(lambda: self.aborted, 0.3)
        result = {"summary": "summary", "shortSummary": "summary", "firstKeptEntryId": "1", "tokensBefore": 120000,
                  "details": {"readFiles": [], "modifiedFiles": []}}
        self.event("auto_compaction_end", action="context-full", aborted=aborted, willRetry=False,
                   **({} if aborted else {"result": result}))
        if aborted:
            raise Aborted

    def word_many(self, count):
        for number in range(1, int(count) + 1):
            said = f"행 {number}"
            if number % 2:
                self.printed(f"echo {said}", said)
            else:
                self.tell([(said, 0)])

    def printed(self, command, output):
        """A command that asks nothing and is over at once."""
        def work(call):
            self.started(call, "bash", {"command": command})
            return output, self.status(0), False

        self.tool("bash", {"command": command}, work)

    def word_stay(self, seconds):
        """A command that goes on after its turn, without an approval."""
        self.unasked = True
        self.shell(f"sleep {float(seconds):g}", background=True)
        self.unasked = False
        _, _, job = list(self.jobs.values())[-1]
        self.record({"spawned": job.process.pid})

    def word_say(self, name):
        with open(name, encoding="utf-8") as file:
            said = json.load(file)
        head = [(piece, 0) for piece in pieces(filled(said["head"]), SAY_CHUNK)]
        self.tell(head + [(piece, said["every"] / 1000) for piece in said["tail"]])
