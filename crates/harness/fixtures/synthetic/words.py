"""The words of the synthetic tool (see `tool.py`), and how it reads lines while one works. Also what
it does without them: one process at a time on a conversation, and the terminal."""

import fcntl
import json
import os
import select
import signal
import subprocess
import sys
import tempfile
import time

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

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

    def take_delegate(self, given):
        """`Open.delegate`: {"server", "program", "arguments"}."""
        servers = {given["server"]: {"command": given["program"], "args": given["arguments"]}} if given else {}
        self.servers = servers
        if not (self.words or {}).get("late"):
            self.start_server(servers)

    def start_server(self, servers):
        def observe(number, text):
            self.record(json.dumps({"reply": number, "text": text}))

        try:
            self.asker.take(servers, cwd=self.folder, observe=observe if (self.words or {}).get("replies") else None)
        except OSError:
            self.servers = {}
            self.record(json.dumps({"serverMissing": True}))

    def asked_word(self, turn, verb, rest):
        """A word of `asker.py`: its answer is the answer of the turn."""
        # The MCP socket can overtake stdout. Make the synthetic caller
        # wait until the adapter saw this turn before asking it for work.
        if verb in ("call", "calls") and self.servers and self.words.get("sync"):
            self.seen_turn = None
            self.write(json.dumps({"waitForTurn": turn}))
            if not self.listen(turn, done=lambda: self.seen_turn == turn):
                return
        gate = self.words.get("callsGate")
        if verb == "calls" and gate:
            with open(gate + ".ready", "w"):
                pass
            if not self.listen(turn, done=lambda: os.path.exists(gate)):
                return
        # A second test conversation can be given the same entry as the first.
        other = self.words.get("otherServer")
        if other and verb == "call" and not self.servers:
            with open(other, encoding="utf-8") as entry:
                self.start_server(json.load(entry))
        server = self.asker.server
        if verb != "shell" and self.servers and (not server or server.process.poll() is not None):
            self.start_server(self.servers)
        work = asker.Work(self.asker, verb, rest, self.folder)
        if self.listen(turn, done=work.done.is_set):
            if verb == "call" and self.servers and self.words.get("items"):
                name, _, arguments = rest.partition(" ")
                self.tool_item(turn, next(iter(self.servers)), name, arguments, work.text)
            self.answer(f"{turn}-answer", turn, work.text)
        else:
            work.cancel()

    def tool_item(self, turn, server, name, arguments, result):
        self.item(f"{turn}-tool", turn, {"kind": "tool", "server": server, "name": name, "input": arguments,
                                        "output": {"text": result, "leftOut": 0}, "status": "done"})

    def word(self, turn, text):
        if self.words.get("child"):
            text = text.removeprefix("Another coding agent of the same user gives you this task through Devbox. Its instruction:\n\n")
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": False})
        verb, separator, rest = text.partition(": ")
        verb = verb if separator or text in ("ask", "compact", "images", "tools") else None
        end = {"type": "completed"}
        if verb == "foreign":
            self.tool_item(turn, "devbox", rest, "{}", "")
        elif verb == "run":
            self.run_word(turn, rest)
        elif verb == "patch":
            self.patch_word(turn, rest)
        elif verb == "edit":
            body, write = self.added(os.path.join(self.folder, rest), "edited")
            write()
            self.item(f"{turn}-files", turn, {**body, "status": "done"})
        elif verb == "images":
            # It takes none.
            self.answer(f"{turn}-images", turn, "그림 없음")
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
        elif verb in asker.WORDS:
            self.asked_word(turn, verb, rest)
        self.stream = None
        if self.turn != turn:
            return
        if end["type"] == "completed" and verb not in asker.WORDS:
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

    def added(self, path, line):
        """The item for one more line at the end of a file, and what writes it."""
        try:
            with open(path, encoding="utf-8", errors="replace") as file:
                held = file.read()
        except FileNotFoundError:
            held = None
        lines = len((held or "").splitlines())
        files = [{"path": path, "change": {"type": "add" if held is None else "edit"},
                  "diff": f"@@ -{lines},0 +{lines + 1} @@\n+{line}\n", "leftOut": 0}]

        def write():
            with open(path, "a", encoding="utf-8") as file:
                file.write(("\n" if held and not held.endswith("\n") else "") + line + "\n")

        return {"kind": "files", "files": files, "more": 0, "status": "running"}, write

    def patch_word(self, turn, name):
        key = f"{turn}-files"
        body, write = self.added(os.path.join(self.folder, os.path.basename(name)), "patched")
        self.item(key, turn, body, True)
        allowed = self.allowed(turn, "files", key, files=body["files"])
        if allowed is None:
            return
        if allowed:
            write()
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
        gate = self.words.get("late")
        if gate and self.servers and not self.asker.server and os.path.exists(gate):
            self.start_server(self.servers)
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

    # The conversation outside its turns.

    def was_there(self, conversation):
        """Whether the script has it as a past one of this folder."""
        past = (self.words or {}).get("past", [])
        return any(talk["id"] == conversation and talk["folder"] == self.folder for talk in past)

    def hold(self, conversation):
        """Keeps the conversation while this process runs. One that another has open is opened all
        the same, as most tools do, and `overlap.log` says so."""
        if conversation in self.held:
            return
        lock = self.held[conversation] = open(self.state_of(conversation) + ".lock", "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            log = os.path.join(os.path.dirname(self.path), "overlap.log")
            with open(log, "a", encoding="utf-8") as file:
                file.write(json.dumps({"id": conversation, "argv": sys.argv}) + "\n")

    def is_typed(self, line=None):
        """Whether a user types to it: a terminal starts it as Devbox does, whose first line is an
        object. Without a line it is asked at the start, where only a screen tells, or at the end of
        the input."""
        if self.typed is None:
            try:
                self.typed = "--resume" in self.arguments and not isinstance(json.loads(line or ""), dict)
            except ValueError:
                self.typed = "--resume" in self.arguments
            if self.typed:
                self.begin_typed(self.arguments[self.arguments.index("--resume") + 1])
        return self.typed

    def begin_typed(self, conversation):
        self.record(json.dumps({"terminal": self.arguments}))
        if self.words is not None:
            self.load(self.state_of(conversation), conversation)
        if self.state["conversation"] != conversation:
            sys.exit(f"no conversation {conversation}")

    def answer_typed(self, line):
        self.record(json.dumps({"typed": line}))
        if line == "exit":
            sys.exit(0)
        self.write(f"echo: {line}")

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
        if self.is_typed(line):
            return self.answer_typed(line)
        self.record(line)
        try:
            message = json.loads(line)
        except ValueError:
            return
        if "turnSeen" in message:
            self.seen_turn = message["turnSeen"]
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
            asker.stop_shells()
            if self.asker.server:
                process = self.asker.server.process
                self.asker.close()
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            # Also what stayed after its turn.
            for stay in self.stays.values():
                self.kill(stay["child"])
