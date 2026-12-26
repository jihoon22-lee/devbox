"""The words of `fake-codex.py` (see there): what a turn does, in the lines of Codex. Also the
threads that are not open here, and `codex resume` in a terminal."""

import hashlib
import json
import os
import signal
import subprocess
import sys
import threading
import time

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

# A piece of what `say:` sends at once.
SAY_CHUNK = 64 * 1024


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


def now_ms():
    return str(time.time_ns() // 1_000_000)


def told(pictures):
    """What `images` answers: how much of each came in, and which."""
    lines = [f"그림 {number}: " + ("읽을 수 없음" if data is None else
                                 f"{len(data)} {hashlib.sha256(data).hexdigest()[:12]}")
             for number, data in enumerate(pictures, 1)]
    return "\n".join(lines) or "그림 없음"


class Command:
    """A command that really runs, in its own group so that all of it can be ended."""

    def __init__(self, server, turn, item, done):
        self.server = server
        self.item = item["id"]
        self.command = item["command"]
        self.process = subprocess.Popen(
            ["bash", "-c", item["command"]], stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
        server.commands[item["processId"]] = self
        threading.Thread(target=self.wait, args=(turn, item, done), daemon=True).start()

    def wait(self, turn, item, done):
        output = self.process.communicate()[0].decode(errors="replace")
        if output:
            self.server.note("item/commandExecution/outputDelta", turnId=turn["id"],
                             itemId=item["id"], delta=output)
        code = self.process.returncode
        with self.server.lock:
            self.server.commands.pop(item["processId"], None)
        self.server.item(turn, dict(item, aggregatedOutput=output, exitCode=code,
                                    status="completed" if code == 0 else "failed"), True)
        done.set()

    def kill(self):
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


class Words:
    """What a turn of `Server` does."""

    def act(self, turn, params):
        text = self.said(turn, params)
        if self.setup.get("child"):
            text = text.removeprefix("Another coding agent of the same user gives you this task through Devbox. Its instruction:\n\n")
        verb, separator, rest = text.partition(": ")
        verb = verb if separator or text in ("ask", "compact", "images", "tools") else None
        status = "completed"
        if verb == "run":
            status = self.command(turn, rest)
        elif verb == "patch":
            status = self.patch(turn, os.path.basename(rest))
        elif verb == "edit":
            status = self.patch(turn, rest, "edited", asks=False)
        elif verb == "images":
            self.answer(turn, told(params["pictures"]))
        elif verb == "ask":
            status = self.questions(turn)
        elif verb == "slow":
            status = self.slow(turn, float(rest))
        elif verb == "hold":
            while not os.path.exists(rest):
                if turn["stop"].wait(0.02):
                    return "interrupted"
        elif verb == "fail":
            error = {"message": rest, "codexErrorInfo": rest}
            turn["record"]["error"] = error
            self.note("error", error=error, willRetry=False, turnId=turn["id"])
            return "failed"
        elif verb == "compact":
            status = self.compaction(turn)
        elif verb == "many":
            self.many(turn, int(rest))
        elif verb == "stay":
            self.stay(turn, rest)
        elif verb == "say":
            status = self.say(turn, rest)
        elif verb in asker.WORDS:
            status = self.asked_word(turn, verb, rest)
        if turn["stop"].is_set():
            return "interrupted"
        if status == "completed" and verb not in asker.WORDS:
            self.answer(turn, "echo: " + text)
        return status

    def asked_word(self, turn, verb, rest):
        """A word of `asker.py`: its answer is the answer of the turn."""
        work = asker.Work(self.asker, verb, rest)
        while not work.done.wait(0.02):
            if turn["stop"].is_set():
                work.cancel()
                return "interrupted"
        self.answer(turn, work.text)
        return "completed"

    def questions(self, turn):
        options = [{"label": label, "description": ""} for label in ("빨강", "파랑")]
        asked = [{"id": "q1", "header": "", "question": "색", "isOther": True, "isSecret": False,
                  "options": options},
                 {"id": "q2", "header": "", "question": "이유", "isOther": False, "isSecret": False,
                  "options": None}]
        result = self.ask(turn, "item/tool/requestUserInput",
                          {"itemId": f"item-{self.number()}", "questions": asked})
        return "interrupted" if result is None else "completed"

    def stream(self, turn):
        """An answer that grows; the returned call adds to it."""
        item = {"type": "agentMessage", "id": f"item-{self.number()}", "text": ""}
        self.item(turn, item, False)

        def add(text):
            item["text"] += text
            self.note("item/agentMessage/delta", turnId=turn["id"], itemId=item["id"], delta=text)

        return add, lambda: self.item(turn, item, True)

    def slow(self, turn, seconds):
        add, end = self.stream(turn)

        def steered():
            while turn["steered"]:
                add(turn["steered"].pop(0))

        for _ in range(round(seconds / 0.2)):
            if turn["stop"].wait(0.2):
                return "interrupted"
            steered()
            add("느림 ")
        steered()
        end()
        return "completed"

    def say(self, turn, name):
        with open(os.path.join(os.getcwd(), name), encoding="utf-8") as file:
            said = json.load(file)
        add, end = self.stream(turn)
        for piece in pieces(said["head"].replace("$now", now_ms()), SAY_CHUNK):
            if turn["stop"].is_set():
                return "interrupted"
            add(piece)
        for piece in said["tail"]:
            if turn["stop"].wait(said["every"] / 1000):
                return "interrupted"
            add(piece.replace("$now", now_ms()))
        end()
        return "completed"

    def command_item(self, command, **more):
        return {"type": "commandExecution", "id": f"item-{self.number()}", "command": command,
                "cwd": os.getcwd(), "processId": str(self.number()),
                "status": "inProgress", "aggregatedOutput": None, "exitCode": None, **more}

    def many(self, turn, count):
        for number in range(1, count + 1):
            if turn["stop"].is_set():
                return
            said = f"행 {number}"
            if number % 2:
                item = self.command_item(f"echo {said}")
                self.item(turn, item, False)
                self.item(turn, dict(item, status="completed", aggregatedOutput=said,
                                     exitCode=0), True)
            else:
                self.answer(turn, said)

    def stay(self, turn, seconds):
        """A command that goes on after its turn, without an approval."""
        item = self.command_item(f"sleep {float(seconds):g}")
        self.item(turn, item, False)
        run = Command(self, turn, item, threading.Event())
        self.record({"spawned": run.process.pid})

    def command(self, turn, command):
        command = command.replace("$now", now_ms())
        item = self.command_item(command)
        self.item(turn, item, False)
        ended = self.approval(turn, "item/commandExecution/requestApproval", {
            "kind": "command", "itemId": item["id"], "environmentId": "local",
            "reason": "the fake asks", "command": command, "cwd": os.getcwd(),
            "availableDecisions": ["accept", "acceptForSession", "cancel"]})
        if ended:
            self.item(turn, dict(item, status="declined"), True)
            return ended
        done = threading.Event()
        Command(self, turn, item, done)
        while not done.wait(0.02):
            if turn["stop"].is_set():
                # It runs on as a background terminal until it is terminated.
                return "interrupted"
        return "completed"

    def patch(self, turn, name, line="patched", asks=True):
        path = os.path.join(os.getcwd(), name)
        try:
            with open(path, encoding="utf-8", errors="replace") as file:
                held = file.read()
        except FileNotFoundError:
            held = None
        if held is None:
            change = {"path": path, "kind": {"type": "add"}, "diff": f"{line}\n"}
        else:
            lines = len(held.splitlines())
            change = {"path": path, "kind": {"type": "update", "move_path": None},
                      "diff": f"@@ -{lines},0 +{lines + 1} @@\n+{line}\n"}
        item = {"type": "fileChange", "id": f"item-{self.number()}", "status": "inProgress",
                "changes": [change]}
        self.item(turn, item, False)
        ended = asks and self.approval(turn, "item/fileChange/requestApproval",
                                       {"itemId": item["id"], "reason": None, "grantRoot": None})
        if ended:
            self.item(turn, dict(item, status="declined"), True)
            return ended
        with open(path, "a", encoding="utf-8") as file:
            file.write(("\n" if held and not held.endswith("\n") else "") + f"{line}\n")
        self.item(turn, dict(item, status="completed"), True)
        return "completed"


def heard(item):
    """The words of the user in an item."""
    return " ".join(part["text"] for part in item["content"] if part["type"] == "text")


class Threads:
    """The threads of the home folder, open here or not: those that were kept, and the `past` ones
    of fake.json, {"id", "folder", "title", "items"} each. An item of these is {"user"}, {"answer"}
    or {"command", "output", "code"}. Reading takes no lock and writes nothing."""

    def turns_of(self, thread, items, now, cwd):
        """The turns that these items make, each from one {"user"} on."""
        turns = []
        for number, item in enumerate(items, 1):
            if "user" in item or not turns:
                turns.append({"id": f"{thread}-turn-{len(turns) + 1}", "status": "completed",
                              "error": None, "items": []})
            own = {"id": f"{thread}-item-{number}"}
            if "user" in item:
                text = {"type": "text", "text": item["user"], "text_elements": []}
                own.update(type="userMessage", clientId=None, content=[text])
            elif "answer" in item:
                own.update(type="agentMessage", text=item["answer"])
            else:
                code = item.get("code", 0)
                own.update(type="commandExecution", command=item["command"], cwd=cwd,
                           processId=None, status="failed" if code else "completed",
                           aggregatedOutput=item.get("output", ""), exitCode=code)
            turns[-1]["items"].append({"turnId": turns[-1]["id"], "item": own,
                                       "startedAtMs": now, "completedAtMs": now})
        return turns

    def past(self):
        """The first of the list is the newest."""
        for age, talk in enumerate(self.setup.get("past", []), 1):
            now = os.path.getmtime(os.path.join(self.home, "fake.json")) - 60 * age
            turns = self.turns_of(talk["id"], talk["items"], int(now * 1000), talk["folder"])
            yield now, {"id": talk["id"], "cwd": talk["folder"], "name": talk["title"],
                        "turns": turns}

    def threads(self):
        """All of them, with when each was last written, the newest first."""
        folder = os.path.join(self.home, "fake-threads")
        found = {}
        for file in os.listdir(folder) if os.path.isdir(folder) else []:
            if file.endswith(".json"):
                path = os.path.join(folder, file)
                with open(path, encoding="utf-8") as kept:
                    found[file.removesuffix(".json")] = (os.path.getmtime(path), json.load(kept))
        for now, thread in self.past():
            found.setdefault(thread["id"], (now, thread))
        return sorted(found.values(), key=lambda one: one[0], reverse=True)

    def stored(self, thread):
        return next((found for _, found in self.threads() if found["id"] == thread), None)

    def listing(self, now, thread):
        """A thread that is not open here, as `thread/list` and `thread/read` give it."""
        said = [entry["item"] for turn in thread["turns"] for entry in turn["items"]]
        first = next((heard(item) for item in said if item["type"] == "userMessage"), "")
        return {
            "id": thread["id"], "sessionId": thread["id"], "preview": first, "ephemeral": False,
            "modelProvider": "openai", "model": thread.get("model"), "createdAt": int(now),
            "updatedAt": int(now), "recencyAt": int(now), "status": {"type": "notLoaded"},
            "path": os.path.join(self.home, "fake-threads", thread["id"] + ".json"),
            "cwd": thread["cwd"], "cliVersion": "0.180.0", "originator": "devbox",
            "source": "vscode", "threadSource": None, "gitInfo": None,
            "name": thread.get("name"), "turns": []}

    def list_threads(self, params):
        listed = [self.listing(now, thread) for now, thread in self.threads()
                  if params.get("cwd") in (None, thread["cwd"])]
        # `page` takes the oldest first.
        return {**self.page(listed[::-1], params, "desc"), "readStates": {}}

    def read(self, method, thread, params):
        if method == "thread/turns/list":
            turns = [{**turn, "items": [], "itemsView": "notLoaded"} for turn in thread["turns"]]
            return self.page(turns, params, "desc")
        if method == "thread/items/list":
            wanted = params.get("turnId")
            entries = [entry for turn in thread["turns"]
                       if wanted in (None, turn["id"]) for entry in turn["items"]]
            return self.page(entries, params, "asc")
        now = next(now for now, found in self.threads() if found["id"] == thread["id"])
        return {"thread": self.listing(now, thread)}

    # The program of the user.

    def linger(self):
        """What `codex resume` leaves behind: a server that goes on writing the thread, and one that
        looks after it. Their command lines are the recorded ones. Whoever asks for them ends them;
        in ten minutes they end by themselves."""
        folder = os.path.join(self.home, "fake-daemon")
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, "app-server"), "w", encoding="utf-8") as file:
            file.write("read -t 600 _\n")
        # Both ends are theirs, so that nothing ever comes.
        silence, end = os.pipe()

        def start(words, *files):
            process = subprocess.Popen(
                ["codex", "app-server", *words], executable="/bin/bash", cwd=folder, stdin=silence,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, pass_fds=(end, *files),
                start_new_session=True)
            return process.pid

        # With the open file it has the lock, also when the terminal is gone.
        server = start(["--listen", "unix"], self.held[self.thread["id"]].fileno())
        self.record({"left": [server, start(["daemon", "pid-update-loop"])]})

    def terminal(self, wanted):
        """`codex resume`: every line is answered once, until `exit` or the end of the input."""
        self.record({"terminal": sys.argv[1:], "folder": os.getcwd()})
        if self.stored(wanted) is None:
            sys.exit(f"Error: No saved session found with ID {wanted}")
        self.hold(wanted)
        self.thread = self.stored(wanted)
        if self.setup.get("linger"):
            self.linger()
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.record({"typed": line, "folder": os.getcwd()})
            if line == "exit":
                return
            said = [{"user": line}, {"answer": f"echo: {line}"}]
            name = f"typed-{self.number()}"
            self.thread["turns"] += self.turns_of(name, said, int(now_ms()), os.getcwd())
            self.save()
            print(f"echo: {line}", flush=True)
