"""The words of the synthetic tool (see `tool.py`), and how it reads lines while one works."""

import json
import os
import select
import signal
import subprocess
import sys
import tempfile
import time

# A piece of what `say:` sends at once.
SAY_CHUNK = 64 * 1024


def now_ms():
    return str(time.time_ns() // 1_000_000)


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


class Words:
    """What `Tool` does with a script that has `{"on": "words"}`."""

    # The words. Each returns early once its turn is no longer the open one.

    def models(self):
        return self.words.get("models", self.probed["models"])

    def usual_model(self):
        models = self.models()
        return next((model["value"] for model in models if model["isDefault"]), models[0]["value"])

    def item(self, key, turn, body, open_=False):
        self.emit("item", {"key": key, "turn": turn, "open": open_, "body": body})

    def answer(self, key, turn, text, open_=False):
        self.item(key, turn, {"kind": "answer", "text": text, "questions": []}, open_)

    def word(self, turn, text):
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": False})
        verb, separator, rest = text.partition(": ")
        verb = verb if separator or text in ("ask", "compact") else None
        end = {"type": "completed"}
        if verb == "run":
            self.run_word(turn, rest)
        elif verb == "patch":
            self.patch_word(turn, rest)
        elif verb == "ask":
            self.ask_word(turn)
        elif verb == "slow":
            self.slow_word(turn, float(rest))
        elif verb == "fail":
            end = {"type": "failed", "reason": "other", "message": rest}
        elif verb == "compact":
            self.compaction(turn)
        elif verb == "many":
            self.many_word(turn, int(rest))
        elif verb == "stay":
            self.stay_word(turn, rest)
        elif verb == "say":
            self.say_word(turn, rest)
        self.stream = None
        if self.turn != turn:
            return
        if end["type"] == "completed":
            self.answer(f"{turn}-answer", turn, f"echo: {text}")
        self.emit("turnEnded", {"turn": turn, "end": end})
        if verb == "stay":
            self.tell_work()

    def listen(self, turn, seconds=float("inf"), done=lambda: False):
        """Takes the lines that come for `seconds` or until `done`. False once the turn is over."""
        deadline = time.monotonic() + seconds
        while self.turn == turn and not done():
            self.pump(min(max(deadline - time.monotonic(), 0), 0.02))
            if self.eof:
                sys.exit(0)
            if time.monotonic() >= deadline:
                break
        return self.turn == turn

    def approve(self, turn, ask, about, answers):
        """The user's answer to a new request; `None` when the turn ended without one."""
        request = f"{turn}-request"
        self.answers.pop(request, None)
        body = {"kind": "request", "id": request, "ask": ask, "answers": answers,
                "complete": True, "state": {"type": "open"}}
        if about:
            body["about"] = about
        self.item(request, turn, body, True)
        if not self.listen(turn, done=lambda: request in self.answers):
            return None
        return self.answers.pop(request)

    def allowed(self, turn, action, about, subject="", files=()):
        ask = {"type": "permission", "action": action, "subject": subject,
               "folder": self.folder, "files": list(files)}
        answer = self.approve(turn, ask, about, ["allowOnce", "refuse"])
        return None if answer is None else answer.get("choice") in ("allowOnce", "allowChat")

    def command_body(self, command, status, output="", code=None):
        body = {"kind": "command", "command": command, "folder": self.folder,
                "output": {"text": output, "leftOut": 0}, "status": status}
        if code is not None:
            body["exitCode"] = code
        return body

    def kill(self, child):
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        child.wait()

    def run_word(self, turn, command):
        key = f"{turn}-command"
        command = command.replace("$now", now_ms())
        self.item(key, turn, self.command_body(command, "running"), True)
        allowed = self.allowed(turn, "command", key, subject=command)
        if allowed is None:
            return
        if not allowed:
            self.item(key, turn, self.command_body(command, "refused"))
            return
        # A file, so that a command that writes much never waits for us.
        with tempfile.TemporaryFile() as output:
            child = subprocess.Popen(
                ["bash", "-c", command], cwd=self.folder, stdin=subprocess.DEVNULL,
                stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                if not self.listen(turn, done=lambda: child.poll() is not None):
                    return
            finally:
                if child.poll() is None:
                    self.kill(child)
            output.seek(0)
            said = output.read().decode(errors="replace")
        status = "done" if child.returncode == 0 else "failed"
        self.item(key, turn, self.command_body(command, status, said, child.returncode))

    def patch_word(self, turn, name):
        key = f"{turn}-files"
        path = os.path.join(self.folder, os.path.basename(name))
        try:
            with open(path, encoding="utf-8", errors="replace") as file:
                held = file.read()
        except FileNotFoundError:
            held = None
        lines = len((held or "").splitlines())
        change = {"type": "add" if held is None else "edit"}
        files = [{"path": path, "change": change, "diff": f"@@ -{lines},0 +{lines + 1} @@\n+patched\n",
                  "leftOut": 0}]
        body = {"kind": "files", "files": files, "more": 0, "status": "running"}
        self.item(key, turn, body, True)
        allowed = self.allowed(turn, "files", key, files=files)
        if allowed is None:
            return
        if allowed:
            with open(path, "a", encoding="utf-8") as file:
                file.write(("\n" if held and not held.endswith("\n") else "") + "patched\n")
        self.item(key, turn, {**body, "status": "done" if allowed else "refused"})

    def ask_word(self, turn):
        def field(name, label, kind, options, required):
            return {"name": name, "label": label, "kind": kind, "preset": [], "required": required,
                    "options": [{"value": option, "label": option} for option in options],
                    "other": bool(options), "secret": False}

        fields = [field("q1", "색", "one", ["빨강", "파랑"], True), field("q2", "이유", "text", [], False)]
        self.approve(turn, {"type": "question", "text": "", "fields": fields}, None, ["refuse"])

    def slow_word(self, turn, seconds):
        key = self.stream = f"{turn}-slow"
        self.answer(key, turn, "", True)
        for _ in range(round(seconds / 0.2)):
            if not self.listen(turn, 0.2):
                return
            self.emit("append", {"key": key, "text": "느림 "})
        self.emit("closed", {"key": key, "status": "done"})

    def compaction(self, turn):
        key = f"{turn}-compaction"
        self.item(key, turn, {"kind": "compaction", "status": "running"}, True)
        if not self.listen(turn, 0.3):
            return False
        self.item(key, turn, {"kind": "compaction", "status": "done"})
        return True

    def many_word(self, turn, count):
        for number in range(1, count + 1):
            # Listens now and then: ten thousand of them take a while.
            if number % 100 == 0 and not self.listen(turn, 0):
                return
            said = f"행 {number}"
            if number % 2:
                self.item(f"{turn}-many{number}", turn, self.command_body(f"echo {said}", "done", said, 0))
            else:
                self.answer(f"{turn}-many{number}", turn, said)

    def stay_word(self, turn, seconds):
        key, command = f"{turn}-stay", f"sleep {seconds}"
        self.item(key, turn, self.command_body(command, "running"), True)
        child = subprocess.Popen(
            ["sleep", seconds], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, start_new_session=True)
        self.record(json.dumps({"spawned": child.pid}))
        self.stays[str(child.pid)] = {"child": child, "key": key, "turn": turn, "command": command}

    def stayed(self, stay, status):
        self.item(stay["key"], stay["turn"], self.command_body(stay["command"], status))

    def tell_work(self):
        work = [{"id": process, "command": stay["command"], "turn": stay["turn"], "process": True}
                for process, stay in self.stays.items()]
        self.emit("work", work)

    def reap(self):
        """Tells of the commands that ended by themselves."""
        ended = [process for process, stay in self.stays.items() if stay["child"].poll() is not None]
        for process in ended:
            stay = self.stays.pop(process)
            self.stayed(stay, "done" if stay["child"].returncode == 0 else "failed")
        if ended:
            self.tell_work()

    def say_word(self, turn, name):
        with open(os.path.join(self.folder, name), encoding="utf-8") as file:
            said = json.load(file)
        key = f"{turn}-say"
        self.answer(key, turn, "", True)
        for piece in pieces(said["head"].replace("$now", now_ms()), SAY_CHUNK):
            if not self.listen(turn, 0):
                return
            self.emit("append", {"key": key, "text": piece})
        for piece in said["tail"]:
            if not self.listen(turn, said["every"] / 1000):
                return
            self.emit("append", {"key": key, "text": piece.replace("$now", now_ms())})
        self.emit("closed", {"key": key, "status": "done"})

    # Lines in, with words: they are read while a word works.

    def next_line(self, timeout):
        """One line of the input, waiting `timeout` seconds for more of it at most."""
        if b"\n" not in self.buffer and not self.eof and select.select([0], [], [], timeout)[0]:
            chunk = os.read(0, 1 << 16)
            self.eof = not chunk
            self.buffer += chunk
        line, found, rest = self.buffer.partition(b"\n")
        if not found:
            return None
        self.buffer = rest
        return line.decode(errors="replace")

    def pump(self, timeout):
        line = self.next_line(timeout)
        if line is not None:
            self.receive(line, during=True)

    def receive(self, line, during=False):
        self.record(line)
        try:
            message = json.loads(line)
        except ValueError:
            return
        command = message.get("command", {}).get("type")
        # One thing is made at a time.
        if during and ("open" in message or command in ("instruct", "compact")):
            self.later.append(message)
        else:
            self.handle(message)

    def serve_words(self):
        # So that what a word runs ends with the tool.
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
        try:
            while True:
                if self.later:
                    self.handle(self.later.pop(0))
                    continue
                line = self.next_line(0.2)
                if line is not None:
                    self.receive(line)
                elif self.eof:
                    return
                self.reap()
        finally:
            # Also what stayed after its turn.
            for stay in self.stays.values():
                self.kill(stay["child"])
