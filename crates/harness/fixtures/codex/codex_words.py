"""The words of `fake-codex.py` (see there): what a turn does, in the lines of Codex."""

import json
import os
import signal
import subprocess
import threading
import time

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
        verb, separator, rest = text.partition(": ")
        verb = verb if separator or text in ("ask", "compact") else None
        status = "completed"
        if verb == "run":
            status = self.command(turn, rest)
        elif verb == "patch":
            status = self.patch(turn, rest)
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
        if turn["stop"].is_set():
            return "interrupted"
        if status == "completed":
            self.answer(turn, "echo: " + text)
        return status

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

    def patch(self, turn, name):
        path = os.path.join(os.getcwd(), os.path.basename(name))
        try:
            with open(path, encoding="utf-8", errors="replace") as file:
                held = file.read()
        except FileNotFoundError:
            held = None
        if held is None:
            change = {"path": path, "kind": {"type": "add"}, "diff": "patched\n"}
        else:
            lines = len(held.splitlines())
            change = {"path": path, "kind": {"type": "update", "move_path": None},
                      "diff": f"@@ -{lines},0 +{lines + 1} @@\n+patched\n"}
        item = {"type": "fileChange", "id": f"item-{self.number()}", "status": "inProgress",
                "changes": [change]}
        self.item(turn, item, False)
        ended = self.approval(turn, "item/fileChange/requestApproval",
                              {"itemId": item["id"], "reason": None, "grantRoot": None})
        if ended:
            self.item(turn, dict(item, status="declined"), True)
            return ended
        with open(path, "a", encoding="utf-8") as file:
            file.write(("\n" if held and not held.endswith("\n") else "") + "patched\n")
        self.item(turn, dict(item, status="completed"), True)
        return "completed"
