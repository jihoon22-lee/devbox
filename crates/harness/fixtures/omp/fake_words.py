"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-omp.py. Used with `"words": true` in fake.json; the words of `Fake.act` are others.

    run: <command>, patch: <file>, edit: <file>, images, ask, slow: <seconds>, fail: <text>, compact,
    many: <n>, stay: <seconds>, say: <file>

`edit` adds a line without asking, `images` tells of the pictures of the instruction. Anything else is only answered.
A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own: `jobs`, by which a command in
the background is ended, is the tool's own there too.
What is not as with the other fakes is so with omp: a form can be sent off without an answer, and refusing it ends the
turn; `patch` writes the whole file anew; the model `refused` is refused when it is set and not when an instruction
names it.

`Kept` is there without the words: a conversation of `past` in fake.json, one process at a time, and the terminal.
"""

import base64
import fcntl
import hashlib
import json
import os
import sys
import time
import uuid

from fake_omp_tools import Aborted, block, stamp

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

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


def told(pictures):
    """What `images` answers: how much of each picture came in, and which."""
    data = [base64.b64decode(picture["data"]) for picture in pictures]
    lines = [f"그림 {number}: {len(one)} {hashlib.sha256(one).hexdigest()[:12]}" for number, one in enumerate(data, 1)]
    return "\n".join(lines) or "그림 없음"


def one_more(name):
    """What a file holds, `None` without one, and what it is to hold with one more line."""
    if not os.path.exists(name):
        return None, "edited\n"
    with open(name, encoding="utf-8") as file:
        held = file.read()
    return held, held + ("\n" if held and not held.endswith("\n") else "") + "edited\n"


class Kept:
    """The record of a conversation, whoever writes it."""

    def past(self, name):
        """What was said in a past conversation of this folder that is asked for by its ID, or by the file with it in
        the name. It is in no list."""
        asked = name.removesuffix(".jsonl").rsplit("_", 1)[-1]
        for talk in self.script.get("past", []):
            if (talk["id"], talk["folder"]) == (asked, os.getcwd()):
                return talk["id"], [self.said_by(item) for item in talk["items"]]
        return None

    def said_by(self, item):
        role = "user" if "user" in item else "assistant"
        return {"role": role, "content": block(item.get("user", item.get("answer", "")))}

    def take_file(self):
        """By the ID of the conversation: before it is written each process has a name of its own for its file."""
        folder = os.path.dirname(self.file)
        os.makedirs(folder, exist_ok=True)
        self.writing = open(os.path.join(folder, f"{self.id}.lock"), "w", encoding="utf-8")
        fcntl.flock(self.writing, fcntl.LOCK_EX | fcntl.LOCK_NB)

    def hold(self):
        """One process writes a conversation. A second one goes on in a new one, and says this; `overlap.log` says so
        too."""
        try:
            return self.take_file()
        except BlockingIOError:
            self.overlap()
        other, self.id = self.file, str(uuid.uuid4())
        self.file = os.path.join(os.path.dirname(other), f"{stamp()}_{self.id}.jsonl")
        self.take_file()
        return (f"Session {other} is open for writing in another omp process, so this session now saves to {self.file} "
                "instead of mixing its entries into that file.")

    def overlap(self):
        with open(os.path.join(self.home, "overlap.log"), "a", encoding="utf-8") as file:
            file.write(json.dumps({"id": self.id, "argv": sys.argv}) + "\n")

    def terminal(self):
        """The program of the user: every line is answered once, until `exit` or the end of the input."""
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.record({"typed": line})
            if line == "exit":
                return
            self.remember({"role": "user", "content": block(line)})
            self.remember({"role": "assistant", "content": block(f"echo: {line}")})
            print(f"echo: {line}", flush=True)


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
        if verb in asker.WORDS and (colon or text == "tools"):
            return self.asked_word(verb, rest)
        word = getattr(self, f"word_{verb}", None) if colon or text in ("ask", "compact", "images") else None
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

    def asked_word(self, verb, rest):
        """A word of `asker.py`: its answer is the answer of the run."""
        work = asker.Work(self.host, verb, rest)
        while not work.done.is_set():
            with self.changed:
                stopped = self.changed.wait_for(lambda: self.aborted or self.closed, 0.02)
            # The worker may be writing a call under the same condition.
            if stopped:
                work.cancel()
                raise Aborted
        self.say(work.text)

    def word_run(self, command):
        self.shell(filled(command))

    def word_patch(self, name):
        name = os.path.basename(name)
        text = "patched\n"
        if os.path.exists(name):
            with open(name, encoding="utf-8") as file:
                text = file.read() + text
        self.patch(name, text)

    def prompt(self, asked):
        if not self.running:
            self.pictures = asked.get("images", [])
        return super().prompt(asked)

    def word_images(self, _):
        self.tell([(told(self.pictures), 0)])

    def word_edit(self, name):
        """As the tool changes a file, with what it held before and after. Nobody is asked."""
        held, text = one_more(name)
        lines = (held or "").splitlines()
        last, number = lines[-1:], len(lines)
        shown = "".join(f" {number}|{line}\n" for line in last) + f"+{number + 1}|edited"
        change = {"path": os.path.join(os.getcwd(), name), "diff": shown, "firstChangedLine": number + 1,
                  "op": "create" if held is None else "update", "oldText": held or "", "newText": text}
        find = "".join(f"@@:find\n{line}\n" for line in last)
        args = {"input": f"@@:open {name}\n{find}@@:rep\n" + "\n".join([*last, "edited"])}

        def work(call):
            self.started(call, "edit", args)
            with open(name, "w", encoding="utf-8") as file:
                file.write(text)
            details = {"diff": shown, "firstChangedLine": number + 1, "perFileResults": [change]}
            return f"Edited {name}", details, False

        self.tool("edit", args, work)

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
