#!/usr/bin/env python3
"""The synthetic tool: a scripted stand-in for an agent tool, for tests.

    tool.py <script.json> (--session-id <id> | --resume <id>) [--folder <work folder>]

The script is [{"on": <line>, "do": [<action>, ...]}]. Each line received takes the first entry
left with the same "on" (probe, open, instruct, steer, answer, interrupt, set, compact, endWork,
close);
without one, the default happens. An action {"flood": bytes, "piece": bytes} appends text in pieces
(16 KiB without "piece"), and {"waitFor": path} goes on once that file is there. In the text of an
event "$now" stands for the Unix time in milliseconds at which its line is written. What was
received is appended to <script.json>.received.jsonl, and what has to survive a restart is kept in
<script.json>.state.json.
"""

import json
import os
import signal
import subprocess
import sys
import time

FLOOD_CHUNK = 16 * 1024
# The items an `append` can add to.
TEXT_KINDS = ("answer", "thinking", "plan", "command", "tool")
# What `{"probe":true}` is answered with when the script says nothing.
PROBED = {
    "type": "ready",
    "version": "1.0.0",
    "models": [
        {"value": "small", "label": "small", "efforts": ["low", "high"], "isDefault": True},
        {"value": "large", "label": "large", "efforts": [], "isDefault": False},
    ],
    "support": [
        *([item, "yes"] for item in (
            "approval", "question", "interrupt", "steer", "resume", "history", "commands",
            "context", "compact", "work")),
        ["delegation", "unknown"],
    ],
}


class Tool:
    def __init__(self, path, arguments):
        self.received = path + ".received.jsonl"
        self.state_path = path + ".state.json"
        with open(path, encoding="utf-8") as file:
            self.script = json.load(file)
        self.arguments = arguments
        self.generation = 1
        self.turns = 0
        self.turn = None  # the open one
        self.items = {}  # open ones, oldest first: key -> (turn, kind)
        self.values = {}
        self.floods = {}  # how many a turn has had
        self.hanging = False
        try:
            with open(self.state_path, encoding="utf-8") as file:
                self.state = json.load(file)
        except FileNotFoundError:
            self.state = {"conversation": None, "accepted": [], "model": None}

    def record(self, line):
        with open(self.received, "a", encoding="utf-8") as file:
            file.write(line + "\n")

    def keep(self):
        temporary = self.state_path + ".new"
        with open(temporary, "w", encoding="utf-8") as file:
            json.dump(self.state, file)
        os.replace(temporary, self.state_path)

    def write(self, line):
        print(line, flush=True)

    def emit(self, kind, value):
        """Writes one event and follows what it says about this conversation."""
        if isinstance(value, dict):
            self.follow(kind, value)
        self.write(json.dumps({"event": {"type": kind, "value": value}}, ensure_ascii=False))

    def follow(self, kind, value):
        if kind == "opened":
            self.state["conversation"] = value["conversation"]
            self.keep()
        elif kind == "accepted":
            self.state["accepted"].append(value["instruction"])
            self.keep()
        elif kind == "reported" and value.get("model"):
            self.state["model"] = value["model"]
            self.keep()
        elif kind == "turnStarted":
            self.turn = value["turn"]
        elif kind == "turnEnded":
            self.turn = None
            # A command may go on after its turn; everything else of it is over.
            self.items = {
                key: (turn, what)
                for key, (turn, what) in self.items.items()
                if turn != value["turn"] or what == "command"
            }
        elif kind == "item" and value["open"]:
            self.items[value["key"]] = (value.get("turn"), value["body"]["kind"])
        elif kind == "item":
            self.items.pop(value["key"], None)
        elif kind == "closed":
            self.items.pop(value["key"], None)
        elif kind == "requestClosed":
            self.items.pop(value["request"], None)

    def next_turn(self):
        self.turns += 1
        return f"g{self.generation}-t{self.turns}"

    def substitute(self, value):
        if isinstance(value, str):
            now = {"now": str(time.time_ns() // 1_000_000)}
            for name, known in (now | self.values).items():
                value = value.replace("$" + name, known)
            return value
        if isinstance(value, list):
            return [self.substitute(item) for item in value]
        if isinstance(value, dict):
            return {key: self.substitute(item) for key, item in value.items()}
        return value

    def flood(self, size, piece):
        """Appends to the newest open item that takes text, or opens one."""
        key = next((k for k, (_, kind) in reversed(self.items.items()) if kind in TEXT_KINDS), None)
        if key is None:
            body = {"kind": "answer", "text": "", "questions": []}
            of = self.turn or f"g{self.generation}"
            self.floods[of] = count = self.floods.get(of, 0) + 1
            # A second one must not replace the closed item of the first.
            key = f"{of}-flood" if count == 1 else f"{of}-flood{count}"
            item = {"key": key, "open": True, "body": body}
            if self.turn:
                item["turn"] = self.turn
            self.emit("item", item)
        while size > 0:
            chunk = min(size, piece)
            self.emit("append", {"key": key, "text": "x" * chunk})
            size -= chunk

    def perform(self, action):
        if "event" in action:
            event = self.substitute(action["event"])
            self.emit(event["type"], event.get("value"))
        elif "sleep" in action:
            time.sleep(action["sleep"] / 1000)
        elif "flood" in action:
            self.flood(action["flood"], action.get("piece", FLOOD_CHUNK))
        elif "waitFor" in action:
            while not os.path.exists(action["waitFor"]):
                time.sleep(0.02)
        elif "stderr" in action:
            print(action["stderr"], file=sys.stderr, flush=True)
        elif "raw" in action:
            self.write(action["raw"])
        elif "spawn" in action:
            child = subprocess.Popen(
                action["spawn"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
            self.record(json.dumps({"spawned": child.pid}))
        elif "exit" in action:
            sys.exit(action["exit"])
        elif "hang" in action:
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
            self.hanging = True

    def scripted(self, on):
        for index, entry in enumerate(self.script):
            if entry["on"] == on:
                del self.script[index]
                for action in entry["do"]:
                    self.perform(action)
                return True
        return False

    def handle(self, message):
        if "probe" in message:
            if not self.scripted("probe"):
                self.write(json.dumps({"probed": PROBED}))
        elif "open" in message:
            self.open(message["open"])
        elif "close" in message:
            if not self.scripted("close") and not self.hanging:
                sys.exit(0)
        elif "command" in message:
            command = message["command"]
            self.take(command)
            if not self.scripted(command["type"]):
                getattr(self, "on_" + command["type"])(command)

    def take(self, command):
        """Remembers what `$id`, `$turn`, `$request` and `$text` stand for."""
        content = command.get("content", {})
        text = content.get("text")
        if content.get("type") == "command":
            text = f"/{content['name']} {content['args']}".rstrip()
        turn = command.get("turn")
        if command["type"] == "instruct":
            turn = self.next_turn()
            model = command.get("settings", {}).get("model")
            if model:
                self.state["model"] = model
                self.keep()
        received = {"id": command.get("id"), "turn": turn, "request": command.get("request"), "text": text}
        self.values = {name: value for name, value in received.items() if value is not None}

    def open(self, asked):
        self.generation = asked["generation"]
        conversation = asked.get("conversation")
        chosen = asked.get("settings", {})
        reported = asked.get("reported", {}).get("model")
        known = conversation is None or conversation["id"] == self.state["conversation"]
        replaced = conversation is not None and not known
        if replaced and conversation["used"]:
            # What is kept stays: this opening changes nothing.
            self.values = {"id": conversation["id"]}
            if not self.scripted("open"):
                self.write(json.dumps({"event": {"type": "openFailed", "value": {"type": "gone"}}}))
            return
        if conversation is None or replaced:
            identifier = asked["fresh"]
            self.state = {"conversation": identifier, "accepted": [], "model": None}
        else:
            identifier = conversation["id"]
        self.values = {"id": identifier}
        if self.scripted("open"):
            return
        kept = self.state["model"]
        if not replaced and conversation and not chosen.get("model") and reported and reported != kept:
            self.emit("openFailed", {"type": "otherSettings"})
            return
        self.emit("opened", {"conversation": identifier, "version": "1.0.0", "replaced": replaced})
        settings = {"model": chosen.get("model") or kept or "synthetic"}
        if chosen.get("effort"):
            settings["effort"] = chosen["effort"]
        if chosen.get("permission"):
            settings["permission"] = {"value": chosen["permission"], "detail": chosen["permission"]}
        self.emit("reported", settings)
        accepted = set(self.state["accepted"])
        for instruction in asked.get("unsettled", []):
            if instruction in accepted:
                self.write(json.dumps({"event": {"type": "accepted", "value": {"instruction": instruction}}}))

    def turn_of(self, turn, text):
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": False})
        body = {"kind": "answer", "text": f"echo: {text}", "questions": []}
        self.emit("item", {"key": f"{turn}-answer", "turn": turn, "open": False, "body": body})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "completed"}})

    def on_instruct(self, command):
        self.emit("accepted", {"instruction": command["id"]})
        self.turn_of(self.values["turn"], self.values.get("text", ""))

    def on_steer(self, command):
        self.emit("accepted", {"instruction": command["id"]})
        # One that arrives after the turn gets its own.
        if self.turn is None:
            self.turn_of(self.next_turn(), self.values.get("text", ""))

    def on_answer(self, command):
        self.emit("requestClosed", {"request": command["request"]})

    def on_interrupt(self, command):
        turn = command["turn"]
        # One that crosses the end of its turn does nothing.
        if turn != self.turn:
            return
        for key, (of, kind) in list(self.items.items()):
            if of != turn:
                continue
            if kind == "request":
                self.emit("requestClosed", {"request": key})
            else:
                self.emit("closed", {"key": key, "status": "stopped"})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "interrupted"}})

    def on_set(self, command):
        key = command["key"]
        value = command.get("value")
        if key == "permission":
            permission = {"detail": value or "default"}
            if value:
                permission["value"] = value
            self.emit("reported", {"permission": permission})
        else:
            default = "synthetic" if key == "model" else "medium"
            self.emit("reported", {key: value or default})

    def on_compact(self, _command):
        turn = self.next_turn()
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": True})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "completed"}})

    def on_endWork(self, _command):
        self.emit("work", [])

    def run(self):
        words = self.arguments
        asked = words[words.index("--folder") + 1] if "--folder" in words else None
        started = {
            "argv": [sys.argv[1], *self.arguments],
            "folder": os.getcwd(),
            "asked": asked,
            "settings": os.environ.get("SYNTHETIC_SETTINGS"),
        }
        self.record(json.dumps(started))
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.record(line)
            try:
                message = json.loads(line)
            except ValueError:
                continue
            self.handle(message)
        while self.hanging:
            time.sleep(60)


if __name__ == "__main__":
    Tool(sys.argv[1], sys.argv[2:]).run()
