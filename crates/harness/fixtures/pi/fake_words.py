"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-pi.py. Used with `"words": true` in fake.json; the words of `Fake.act` are others.

    run: <command>, patch: <file>, edit: <file>, images, ask, slow: <seconds>, fail: <text>, compact,
    many: <n>, stay: <seconds>, say: <file>

`edit` adds a line without asking, `images` tells of the pictures of the instruction. Anything else is only answered.
A turn that was not stopped or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with Pi: it asks for no approval, so before `run` and `patch` an extension
asks whether to go on, as the recorded one does (`dialogs.jsonl`); `ask` is one dialog of an extension; nothing tells
of what `stay` leaves; the model `refused` is refused when it is set and not when an instruction names it.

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

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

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

    def hold(self):
        """Keeps the conversation while this process runs, by its ID: one that is not written yet can have several
        names for its file. One that another has open is opened all the same, as the tool does, and `overlap.log` says
        so."""
        folder = os.path.dirname(self.file)
        os.makedirs(folder, exist_ok=True)
        self.held = open(os.path.join(folder, f"{self.id}.lock"), "w")
        try:
            fcntl.flock(self.held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            with open(os.path.join(self.home, "overlap.log"), "a", encoding="utf-8") as file:
                file.write(json.dumps({"id": self.id, "argv": sys.argv}) + "\n")

    def terminal(self):
        """The program of the user: every line is answered once, until `exit` or the end of the input."""
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.keep({"typed": line})
            if line == "exit":
                return
            self.remember({"role": "user", "content": block(line)})
            self.remember({"role": "assistant", "content": block(f"echo: {line}")})
            print(f"echo: {line}", flush=True)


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
        if verb in asker.WORDS and (colon or text == "tools"):
            return self.asked_word(verb, rest)
        word = getattr(self, f"word_{verb}", None) if colon or text in ("ask", "compact", "images") else None
        # A word that ends the run says so.
        if not (word and word(rest)):
            self.say(f"echo: {text}")

    def asked_word(self, verb, rest):
        """A word of `asker.py`: its answer is the answer of the run."""
        work = asker.Work(self.asker, verb, rest)
        while not work.done.is_set():
            if self.aborted.wait(0.02):
                work.cancel()
                raise Aborted
        self.say(work.text)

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

    def prompt(self, asked):
        if not self.running:
            self.pictures = asked.get("images", [])
        return super().prompt(asked)

    def word_images(self, _):
        self.tell([(told(self.pictures), 0)])

    def word_edit(self, name):
        """As the tool changes a file: with the text before and after, or all of a new one."""
        held, text = one_more(name)

        def write(said, details):
            def work(_call):
                with open(name, "w", encoding="utf-8") as file:
                    file.write(text)
                return {"content": block(said), "details": details}, False

            return work

        if held is None:
            said = f"Successfully wrote {len(text.encode())} bytes to {name}"
            return self.tool("write", {"path": name, "content": text}, write(said, {}))
        lines = held.splitlines()
        last, number = lines[-1] if lines else "", len(lines)
        patch = f"--- {name}\n+++ {name}\n@@ -{number},1 +{number},2 @@\n {last}\n+edited\n"
        details = {"diff": f" {number} {last}\n+{number + 1} edited", "patch": patch, "firstChangedLine": number + 1}
        args = {"path": name, "edits": [{"oldText": last, "newText": f"{last}\nedited"}]}
        self.tool("edit", args, write(f"Successfully replaced 1 block(s) in {name}.", details))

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
